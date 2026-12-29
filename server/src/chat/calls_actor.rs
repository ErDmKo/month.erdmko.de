use std::sync::LazyLock;
use std::time::{Duration, Instant};

use actix::{Addr, AsyncContext};
use actix_web_actors::ws;
use chrono::Utc;
use log::{info, warn};

use crate::auth::db as auth_db;
use crate::auth::service::normalize_wallet_address;
use crate::chat::calls::{
    ActiveCall, CALL_RING_TIMEOUT, CallActionError, CallRegistry, DisconnectCallOutcome,
    InitiateOutcome, RateLimitError,
};
use crate::chat::db::{self as chat_db, CALL_DECLINE_BAN_DURATION_SECS};
use crate::chat::service as chat_service;
use crate::generated::chat::CallEndReason;
use crate::pages::chat::chat_actor::{BroadcastEvent, CHAT_ROOMS, ChatWs};

pub(crate) static CALL_REGISTRY: LazyLock<CallRegistry<Addr<ChatWs>>> =
    LazyLock::new(CallRegistry::new);

#[cfg(test)]
static TEST_WALLET_RING_TIMEOUTS: LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, Duration>>,
> = LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

#[cfg(test)]
pub(crate) fn set_test_ring_timeout_for_wallet(wallet: &str, timeout: Option<Duration>) {
    let mut guard = TEST_WALLET_RING_TIMEOUTS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    match timeout {
        Some(duration) => {
            guard.insert(wallet.to_ascii_lowercase(), duration);
        }
        None => {
            guard.remove(&wallet.to_ascii_lowercase());
        }
    }
}

fn effective_ring_timeout(caller_wallet: &str) -> Duration {
    #[cfg(test)]
    {
        if let Some(duration) = TEST_WALLET_RING_TIMEOUTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(caller_wallet)
            .copied()
        {
            return duration;
        }
    }
    let _ = caller_wallet;
    CALL_RING_TIMEOUT
}

impl ChatWs {
    pub(crate) fn on_call_initiate(
        &mut self,
        request_id: Option<String>,
        target_wallet: String,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        if !self.verify_active_token(None, request_id.as_deref(), ctx) {
            return;
        }

        let target_wallet = match normalize_wallet_address(&target_wallet) {
            Ok(wallet) => wallet,
            Err(err) => {
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    "VALIDATION_ERROR",
                    err.message(),
                );
                return;
            }
        };

        if target_wallet == self.sender_id {
            Self::send_error(
                None,
                &self.sender_id,
                ctx,
                request_id.as_deref(),
                "VALIDATION_ERROR",
                "Cannot call your own wallet address.",
            );
            return;
        }

        let now_instant = Instant::now();
        if let Err(err) = CALL_REGISTRY.check_initiate_rate_limit(&self.sender_id, now_instant) {
            let reason = match err {
                RateLimitError::CallerBurstExceeded => "caller_burst_exceeded",
                RateLimitError::TableFull => "rate_limit_table_full",
            };
            warn!(
                "event=call_error sender_id={} target_wallet={} code=RATE_LIMITED reason={}",
                self.sender_id, target_wallet, reason
            );
            Self::send_error(
                None,
                &self.sender_id,
                ctx,
                request_id.as_deref(),
                "RATE_LIMITED",
                "Too many call attempts right now. Try again shortly.",
            );
            return;
        }

        let now_unix = Utc::now().timestamp();
        let mut conn = match self.app_ctx.pool.get() {
            Ok(conn) => conn,
            Err(err) => {
                warn!(
                    "event=call_error sender_id={} code=INTERNAL error={:?}",
                    self.sender_id, err
                );
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    "INTERNAL",
                    "Failed to acquire DB connection.",
                );
                return;
            }
        };

        // Target must have an active paid profile; otherwise report NOT_REGISTERED (invite hook).
        let target_profile = match auth_db::get_wallet_profile(
            &conn,
            &target_wallet,
            now_unix,
            self.access_duration_secs,
        ) {
            Ok(profile) => profile,
            Err(err) => {
                warn!(
                    "event=call_error sender_id={} target_wallet={} code=INTERNAL error={:?}",
                    self.sender_id, target_wallet, err
                );
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    "INTERNAL",
                    "Failed to query target wallet profile.",
                );
                return;
            }
        };
        if !target_profile.has_active_access {
            info!(
                "event=call_ended caller={} target={} call_id=0 reason=NOT_REGISTERED",
                self.sender_id, target_wallet
            );
            ctx.binary(chat_service::call_ended_payload(
                request_id.as_deref(),
                0,
                CallEndReason::NotRegistered,
            ));
            return;
        }

        // Calling back a wallet you previously declined clears their 1-hour ban.
        if let Err(err) = chat_db::clear_call_decline_ban(&conn, &target_wallet, &self.sender_id) {
            warn!(
                "event=call_error sender_id={} target_wallet={} code=INTERNAL error={:?}",
                self.sender_id, target_wallet, err
            );
        }

        // Check persistent 1-hour decline ban *before* presence/busy checks so the callee is
        // never disturbed and their online status is not leaked.
        match chat_db::has_active_call_decline_ban(&conn, &self.sender_id, &target_wallet, now_unix)
        {
            Ok(true) => {
                info!(
                    "event=call_ended caller={} target={} call_id=0 reason=DECLINED detail=decline_ban_active",
                    self.sender_id, target_wallet
                );
                ctx.binary(chat_service::call_ended_payload(
                    request_id.as_deref(),
                    0,
                    CallEndReason::Declined,
                ));
                return;
            }
            Ok(false) => {}
            Err(err) => {
                warn!(
                    "event=call_error sender_id={} target_wallet={} code=INTERNAL error={:?}",
                    self.sender_id, target_wallet, err
                );
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    "INTERNAL",
                    "Failed to check call ban state.",
                );
                return;
            }
        }

        if crate::voice::is_user_in_voice(&self.sender_id) {
            Self::send_error(
                None,
                &self.sender_id,
                ctx,
                request_id.as_deref(),
                "CALL_ALREADY_ACTIVE",
                "Leave your current voice session before starting a new call.",
            );
            return;
        }

        let callee_online = CHAT_ROOMS.is_user_online(&target_wallet);
        let callee_in_voice = crate::voice::is_user_in_voice(&target_wallet);
        let caller_origin = ctx.address();

        match CALL_REGISTRY.try_initiate(
            &self.sender_id,
            &target_wallet,
            caller_origin.clone(),
            callee_online,
            callee_in_voice,
            now_instant,
        ) {
            InitiateOutcome::GlareMatched(existing_call) => {
                info!(
                    "event=call_glare_matched call_id={} caller={} callee={}",
                    existing_call.call_id, existing_call.caller_wallet, existing_call.callee_wallet
                );
                self.finalize_accepted_call(&mut conn, existing_call, request_id, ctx);
            }
            InitiateOutcome::CallerAlreadyActive => {
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    "CALL_ALREADY_ACTIVE",
                    "You already have an active ringing call.",
                );
            }
            InitiateOutcome::TargetOffline => {
                info!(
                    "event=call_ended caller={} target={} call_id=0 reason=OFFLINE",
                    self.sender_id, target_wallet
                );
                ctx.binary(chat_service::call_ended_payload(
                    request_id.as_deref(),
                    0,
                    CallEndReason::Offline,
                ));
            }
            InitiateOutcome::TargetBusy => {
                info!(
                    "event=call_ended caller={} target={} call_id=0 reason=BUSY",
                    self.sender_id, target_wallet
                );
                ctx.binary(chat_service::call_ended_payload(
                    request_id.as_deref(),
                    0,
                    CallEndReason::Busy,
                ));
            }
            InitiateOutcome::CapacityExceeded { active_calls } => {
                warn!(
                    "event=call_error sender_id={} target_wallet={} code=CALL_CAPACITY_EXCEEDED active_calls={}",
                    self.sender_id, target_wallet, active_calls
                );
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    "CALL_CAPACITY_EXCEEDED",
                    "Too many active calls right now. Try again shortly.",
                );
            }
            InitiateOutcome::Ringing(call_id) => {
                drop(conn);
                info!(
                    "event=call_ringing call_id={} caller={} callee={}",
                    call_id, self.sender_id, target_wallet
                );
                // Only the originating calling tab owns this outgoing call.
                ctx.binary(chat_service::call_ringing_payload(
                    request_id.as_deref(),
                    call_id,
                    &target_wallet,
                ));
                // Incoming call fans out to all connected tabs of the callee.
                Self::send_to_user(
                    &target_wallet,
                    chat_service::call_incoming_payload(call_id, &self.sender_id),
                );
                Self::spawn_call_timeout(call_id, effective_ring_timeout(&self.sender_id));
            }
        }
    }

    pub(crate) fn on_call_accept(
        &mut self,
        request_id: Option<String>,
        call_id: u32,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        if !self.verify_active_token(None, request_id.as_deref(), ctx) {
            return;
        }

        let call = match CALL_REGISTRY.take_for_callee(call_id, &self.sender_id) {
            Ok(call) => call,
            Err(CallActionError::NotFound) => {
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    "CALL_NOT_FOUND",
                    "Call is no longer active.",
                );
                return;
            }
            Err(CallActionError::Forbidden) => {
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    "FORBIDDEN",
                    "You are not the recipient of this call.",
                );
                return;
            }
        };

        let mut conn = match self.app_ctx.pool.get() {
            Ok(conn) => conn,
            Err(err) => {
                warn!(
                    "event=call_error call_id={} sender_id={} code=INTERNAL error={:?}",
                    call.call_id, self.sender_id, err
                );
                Self::abort_failed_accept(&call, request_id.as_deref(), ctx);
                return;
            }
        };

        self.finalize_accepted_call(&mut conn, call, request_id, ctx);
    }

    pub(crate) fn on_call_decline(
        &mut self,
        request_id: Option<String>,
        call_id: u32,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        if !self.verify_active_token(None, request_id.as_deref(), ctx) {
            return;
        }

        let call = match CALL_REGISTRY.take_for_callee(call_id, &self.sender_id) {
            Ok(call) => call,
            Err(CallActionError::NotFound) => {
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    "CALL_NOT_FOUND",
                    "Call is no longer active.",
                );
                return;
            }
            Err(CallActionError::Forbidden) => {
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    "FORBIDDEN",
                    "You are not the recipient of this call.",
                );
                return;
            }
        };

        let now_unix = Utc::now().timestamp();
        match self.app_ctx.pool.get() {
            Ok(conn) => {
                if let Err(err) = chat_db::record_call_decline_ban(
                    &conn,
                    &call.caller_wallet,
                    &call.callee_wallet,
                    now_unix,
                    CALL_DECLINE_BAN_DURATION_SECS,
                ) {
                    warn!(
                        "event=call_error call_id={} caller={} callee={} code=INTERNAL error={:?}",
                        call.call_id, call.caller_wallet, call.callee_wallet, err
                    );
                }
            }
            Err(err) => {
                warn!(
                    "event=call_error call_id={} sender_id={} code=INTERNAL error={:?}",
                    call.call_id, self.sender_id, err
                );
            }
        }

        info!(
            "event=call_ended call_id={} caller={} callee={} reason=DECLINED",
            call.call_id, call.caller_wallet, call.callee_wallet
        );

        call.caller_origin
            .do_send(BroadcastEvent(chat_service::call_ended_payload(
                None,
                call.call_id,
                CallEndReason::Declined,
            )));
        ctx.binary(chat_service::call_ended_payload(
            request_id.as_deref(),
            call.call_id,
            CallEndReason::Declined,
        ));
        Self::send_to_other_tabs(
            &call.callee_wallet,
            &ctx.address(),
            chat_service::call_ended_payload(None, call.call_id, CallEndReason::HandledElsewhere),
        );
    }

    pub(crate) fn on_call_cancel(
        &mut self,
        request_id: Option<String>,
        call_id: u32,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        if !self.verify_active_token(None, request_id.as_deref(), ctx) {
            return;
        }

        let call = match CALL_REGISTRY.take_for_caller(call_id, &self.sender_id) {
            Ok(call) => call,
            Err(CallActionError::NotFound) => {
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    "CALL_NOT_FOUND",
                    "Call is no longer active.",
                );
                return;
            }
            Err(CallActionError::Forbidden) => {
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    "FORBIDDEN",
                    "You are not the caller of this call.",
                );
                return;
            }
        };

        info!(
            "event=call_ended call_id={} caller={} callee={} reason=CANCELED",
            call.call_id, call.caller_wallet, call.callee_wallet
        );

        let this_tab = ctx.address();
        ctx.binary(chat_service::call_ended_payload(
            request_id.as_deref(),
            call.call_id,
            CallEndReason::Canceled,
        ));
        if call.caller_origin != this_tab {
            call.caller_origin
                .do_send(BroadcastEvent(chat_service::call_ended_payload(
                    None,
                    call.call_id,
                    CallEndReason::HandledElsewhere,
                )));
        }
        Self::send_to_user(
            &call.callee_wallet,
            chat_service::call_ended_payload(None, call.call_id, CallEndReason::Canceled),
        );
    }

    pub(crate) fn cleanup_calls_on_disconnect(&self, disconnected_tab: &Addr<Self>) {
        let still_online = CHAT_ROOMS.is_user_online(&self.sender_id);
        let Some(outcome) =
            CALL_REGISTRY.take_on_disconnect(&self.sender_id, disconnected_tab, still_online)
        else {
            return;
        };

        match outcome {
            DisconnectCallOutcome::CallerOriginDisconnected(call) => {
                info!(
                    "event=call_ended call_id={} caller={} callee={} reason=CANCELED detail=caller_tab_disconnected",
                    call.call_id, call.caller_wallet, call.callee_wallet
                );
                Self::send_to_user(
                    &call.callee_wallet,
                    chat_service::call_ended_payload(None, call.call_id, CallEndReason::Canceled),
                );
            }
            DisconnectCallOutcome::CalleeWentOffline(call) => {
                info!(
                    "event=call_ended call_id={} caller={} callee={} reason=OFFLINE detail=callee_disconnected",
                    call.call_id, call.caller_wallet, call.callee_wallet
                );
                call.caller_origin
                    .do_send(BroadcastEvent(chat_service::call_ended_payload(
                        None,
                        call.call_id,
                        CallEndReason::Offline,
                    )));
            }
        }
    }

    fn finalize_accepted_call(
        &self,
        conn: &mut rusqlite::Connection,
        call: ActiveCall<Addr<Self>>,
        accepting_request_id: Option<String>,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        let room = match chat_db::get_or_create_private_pair_room(
            conn,
            &call.caller_wallet,
            &call.callee_wallet,
        ) {
            Ok(room) => room,
            Err(err) => {
                warn!(
                    "event=call_error call_id={} caller={} callee={} code={} error={:?}",
                    call.call_id,
                    call.caller_wallet,
                    call.callee_wallet,
                    err.code(),
                    err
                );
                Self::abort_failed_accept(&call, accepting_request_id.as_deref(), ctx);
                return;
            }
        };

        info!(
            "event=call_accepted call_id={} caller={} callee={} room_id={} room_slug={}",
            call.call_id, call.caller_wallet, call.callee_wallet, room.id, room.slug
        );

        // Accepting callee tab receives ServerCallAccepted with its request_id.
        ctx.binary(chat_service::call_accepted_payload(
            accepting_request_id.as_deref(),
            call.call_id,
            &room.slug,
            &call.caller_wallet,
        ));
        // Sibling tabs of the callee silently dismiss their incoming call overlay.
        Self::send_to_other_tabs(
            &call.callee_wallet,
            &ctx.address(),
            chat_service::call_ended_payload(None, call.call_id, CallEndReason::HandledElsewhere),
        );
        // Only the caller's originating tab receives ServerCallAccepted.
        call.caller_origin
            .do_send(BroadcastEvent(chat_service::call_accepted_payload(
                None,
                call.call_id,
                &room.slug,
                &call.callee_wallet,
            )));
    }

    fn abort_failed_accept(
        call: &ActiveCall<Addr<Self>>,
        request_id: Option<&str>,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        Self::send_error(
            None,
            &call.callee_wallet,
            ctx,
            request_id,
            "INTERNAL",
            "Failed to open private room for this call.",
        );
        call.caller_origin
            .do_send(BroadcastEvent(chat_service::call_ended_payload(
                None,
                call.call_id,
                CallEndReason::Canceled,
            )));
        Self::send_to_other_tabs(
            &call.callee_wallet,
            &ctx.address(),
            chat_service::call_ended_payload(None, call.call_id, CallEndReason::HandledElsewhere),
        );
    }

    fn spawn_call_timeout(call_id: u32, timeout: Duration) {
        actix_web::rt::spawn(async move {
            actix_web::rt::time::sleep(timeout).await;
            let Some(call) = CALL_REGISTRY.expire_call(call_id) else {
                return;
            };
            info!(
                "event=call_ended call_id={} caller={} callee={} reason=TIMEOUT",
                call.call_id, call.caller_wallet, call.callee_wallet
            );
            let payload =
                chat_service::call_ended_payload(None, call.call_id, CallEndReason::Timeout);
            call.caller_origin.do_send(BroadcastEvent(payload.clone()));
            Self::send_to_user(&call.callee_wallet, payload);
        });
    }
}
