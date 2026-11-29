use actix::{AsyncContext, Handler, Message};
use actix_web_actors::ws;
use chrono::Utc;
use log::{info, warn};

use crate::auth::service::normalize_wallet_address;
use crate::chat::db::ChatMessage;
use crate::chat::service::{self as chat_service};
use crate::pages::chat::chat_actor::{ChatWs, PushEvent};

#[derive(Message)]
#[rtype(result = "()")]
struct JoinRoomReady {
    seq: u64,
    request_id: Option<String>,
    room_id: i64,
    room_slug: String,
    sender_name: String,
    history: Vec<ChatMessage>,
}

impl Handler<JoinRoomReady> for ChatWs {
    type Result = ();
    fn handle(&mut self, msg: JoinRoomReady, ctx: &mut Self::Context) {
        if self
            .left_room_seq
            .get(&msg.room_id)
            .is_some_and(|&left_seq| left_seq > msg.seq)
        {
            return;
        }
        self.session.set_nickname(msg.sender_name.clone());
        self.joined_rooms.insert(msg.room_id);
        ChatWs::register_room_member(msg.room_id, ctx.address());
        info!(
            "event=chat_join room_id={} room_slug={} sender_id={} nickname={}",
            msg.room_id, msg.room_slug, self.sender_id, msg.sender_name
        );
        ctx.binary(chat_service::joined_payload(
            msg.request_id,
            &self.sender_id,
            &msg.sender_name,
            &msg.room_slug,
            msg.room_id,
        ));
        ctx.binary(chat_service::history_payload(msg.room_id, &msg.history));
    }
}

impl ChatWs {
    pub(crate) fn on_join(
        &mut self,
        request_id: Option<String>,
        room_slug: String,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        let room_slug = match chat_service::validate_room_slug(&room_slug) {
            Ok(slug) => slug,
            Err(err) => {
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    err.code(),
                    err.message(),
                );
                return;
            }
        };

        if normalize_wallet_address(&self.sender_id).is_err() {
            Self::send_error(
                None,
                &self.sender_id,
                ctx,
                request_id.as_deref(),
                "PAYMENT_REQUIRED",
                "Authenticated wallet with active paid access is required.",
            );
            return;
        }

        let now_unix = Utc::now().timestamp();
        let conn = match self.app_ctx.pool.get() {
            Ok(c) => c,
            Err(err) => {
                warn!(
                    "event=chat_error room_slug={} sender_id={} code=INTERNAL request_id={} error={:?}",
                    room_slug,
                    self.sender_id,
                    request_id.as_deref().unwrap_or("null"),
                    err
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

        let profile = match self.verify_session_and_access(&conn, now_unix) {
            Ok(p) => p,
            Err((code, message)) => {
                drop(conn);
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    code,
                    message,
                );
                if code == "UNAUTHORIZED" || code == "PAYMENT_REQUIRED" {
                    self.close_for_revoked_access(code, ctx);
                }
                return;
            }
        };

        match crate::chat::db::check_room_access(&conn, &room_slug, &self.sender_id) {
            Ok(crate::chat::db::RoomAccess::Public)
            | Ok(crate::chat::db::RoomAccess::PrivateMember { .. }) => {}
            Ok(crate::chat::db::RoomAccess::Forbidden) => {
                drop(conn);
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    "FORBIDDEN",
                    "You do not have access to this room.",
                );
                return;
            }
            Err(err) => {
                drop(conn);
                warn!(
                    "event=chat_error room_slug={} sender_id={} code={} request_id={} error={:?} details={:?}",
                    room_slug,
                    self.sender_id,
                    err.code(),
                    request_id.as_deref().unwrap_or("null"),
                    err,
                    err.details()
                );
                Self::send_error(
                    None,
                    &self.sender_id,
                    ctx,
                    request_id.as_deref(),
                    err.code(),
                    err.message(),
                );
                return;
            }
        }
        drop(conn);

        let Some(valid_nickname) = profile
            .nickname
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
        else {
            Self::send_error(
                None,
                &self.sender_id,
                ctx,
                request_id.as_deref(),
                "VALIDATION_ERROR",
                "Nickname must be set on your wallet profile before joining a room.",
            );
            return;
        };

        let seq = self.next_join_seq();
        let sender_id = self.sender_id.clone();
        let app_ctx = self.app_ctx.clone();
        let addr = ctx.address();
        actix_web::rt::spawn(async move {
            let (room_id, history_items) = match chat_service::join_room_and_get_history(
                &app_ctx, &room_slug,
            )
            .await
            {
                Ok(res) => res,
                Err(err) => {
                    warn!(
                        "event=chat_error room_slug={} sender_id={} code={} request_id={} error={:?} details={:?}",
                        room_slug,
                        sender_id,
                        err.code(),
                        request_id.as_deref().unwrap_or("null"),
                        err,
                        err.details()
                    );
                    addr.do_send(PushEvent(chat_service::error_payload_from_error(
                        request_id.as_deref(),
                        &err,
                    )));
                    return;
                }
            };
            addr.do_send(JoinRoomReady {
                seq,
                request_id,
                room_id,
                room_slug,
                sender_name: valid_nickname,
                history: history_items,
            });
        });
    }

    pub(crate) fn on_leave_room(
        &mut self,
        request_id: Option<String>,
        room_id: i64,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        if room_id <= 0 {
            Self::send_error(
                Some(room_id),
                &self.sender_id,
                ctx,
                request_id.as_deref(),
                "VALIDATION_ERROR",
                "Room id must be a positive integer.",
            );
            return;
        }

        if !self.verify_active_token(Some(room_id), request_id.as_deref(), ctx) {
            return;
        }

        // Invalidate any in-flight Join that resolves to this room_id.
        let seq = self.next_join_seq();
        self.left_room_seq.insert(room_id, seq);
        self.joined_rooms.remove(&room_id);
        ChatWs::remove_room_member(room_id, &ctx.address());

        for upload_id in self.uploads.cancel_room_uploads(room_id) {
            info!(
                "event=attachment_upload_cancelled upload_id={} room_id={} sender_id={} reason=leave_room",
                upload_id, room_id, self.sender_id,
            );
        }

        if self
            .session
            .voice
            .as_ref()
            .is_some_and(|v| v.room_id == room_id)
        {
            self.do_voice_leave();
        }

        info!(
            "event=chat_leave_room room_id={} sender_id={}",
            room_id, self.sender_id
        );
        ctx.binary(chat_service::left_room_payload(
            request_id.as_deref(),
            room_id,
        ));
    }

    pub(crate) fn on_message(
        &mut self,
        request_id: Option<String>,
        room_id: i64,
        body: String,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        let Some(sender_name) = self.require_joined_room(room_id, request_id.as_deref(), ctx)
        else {
            return;
        };
        if self.session.is_rate_limited() {
            Self::send_error(
                Some(room_id),
                &self.sender_id,
                ctx,
                request_id.as_deref(),
                "RATE_LIMITED",
                "Rate limit exceeded. Try again shortly.",
            );
            return;
        }
        let sender_id = self.sender_id.clone();
        let app_ctx = self.app_ctx.clone();
        let addr = ctx.address();
        actix_web::rt::spawn(async move {
            match chat_service::persist_message(&app_ctx, room_id, &sender_id, &sender_name, &body)
                .await
            {
                Ok(item) => {
                    info!(
                        "event=chat_message room_id={} sender_id={} body_len={}",
                        room_id,
                        sender_id,
                        item.body.chars().count()
                    );
                    ChatWs::broadcast_to_room(
                        room_id,
                        chat_service::message_payload(&item, request_id.as_deref()),
                    );
                }
                Err(err) => {
                    warn!(
                        "event=chat_error room_id={} sender_id={} code={} request_id={} error={:?} details={:?}",
                        room_id,
                        sender_id,
                        err.code(),
                        request_id.as_deref().unwrap_or("null"),
                        err,
                        err.details()
                    );
                    addr.do_send(PushEvent(chat_service::error_payload_from_error(
                        request_id.as_deref(),
                        &err,
                    )));
                }
            }
        });
    }

    pub(crate) fn on_delete(
        &mut self,
        request_id: Option<String>,
        room_id: i64,
        message_id: i64,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        let Some(_) = self.require_joined_room(room_id, request_id.as_deref(), ctx) else {
            return;
        };
        let sender_id = self.sender_id.clone();
        let app_ctx = self.app_ctx.clone();
        let addr = ctx.address();
        actix_web::rt::spawn(async move {
            match chat_service::delete_message(&app_ctx, room_id, message_id, &sender_id).await {
                Ok(true) => {
                    info!(
                        "event=chat_delete room_id={} sender_id={} message_id={}",
                        room_id, sender_id, message_id
                    );
                    ChatWs::broadcast_to_room(
                        room_id,
                        chat_service::deleted_payload(room_id, message_id),
                    );
                }
                Ok(false) => {
                    warn!(
                        "event=chat_error room_id={} sender_id={} code=VALIDATION_ERROR request_id={}",
                        room_id,
                        sender_id,
                        request_id.as_deref().unwrap_or("null")
                    );
                    addr.do_send(PushEvent(chat_service::error_payload(
                        request_id.as_deref(),
                        "VALIDATION_ERROR",
                        "Message not found.",
                    )));
                }
                Err(err) => {
                    warn!(
                        "event=chat_error room_id={} sender_id={} code={} request_id={} error={:?} details={:?}",
                        room_id,
                        sender_id,
                        err.code(),
                        request_id.as_deref().unwrap_or("null"),
                        err,
                        err.details()
                    );
                    addr.do_send(PushEvent(chat_service::error_payload_from_error(
                        request_id.as_deref(),
                        &err,
                    )));
                }
            }
        });
    }
}
