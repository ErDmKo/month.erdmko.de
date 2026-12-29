use actix_web::http::{StatusCode, header};
use actix_web::{Error, HttpRequest, HttpResponse, Result, get, route, web};
use actix_web_actors::ws;
use log::warn;
use serde::{Deserialize, Serialize};
use tera::Context;

use super::utils;
use crate::app::AppCtx;
use crate::attachments::service::UploadSessionState;
use crate::chat::service::{self as chat_service, ChatSessionState};

pub(crate) mod chat_actor;
mod dispatch;

use chat_actor::ChatWs;

#[derive(Serialize)]
pub struct FeaturedRoom {
    pub slug: &'static str,
    pub title: &'static str,
    pub description: &'static str,
}

pub const PUBLIC_CHAT_ROOMS: &[FeaturedRoom] = &[
    FeaturedRoom {
        slug: "general",
        title: "General Lobby",
        description: "Shared lobby for general discussion, quick messages, and voice calls.",
    },
    FeaturedRoom {
        slug: "rust",
        title: "Rust & Systems",
        description: "Actix Web, Bazel builds, GStreamer pipelines, and systems programming.",
    },
    FeaturedRoom {
        slug: "web3",
        title: "Web3 & Ethereum",
        description: "Sign-In with Ethereum (SIWE), wallet identity, and browser cryptography.",
    },
    FeaturedRoom {
        slug: "voice",
        title: "Voice Lounge",
        description: "Low-latency browser voice channel for testing audio and group calls.",
    },
];

pub fn is_public_chat_room(room_id: &str) -> bool {
    PUBLIC_CHAT_ROOMS.iter().any(|r| r.slug == room_id)
}

#[derive(Deserialize)]
pub struct ChatLandingQuery {
    pub room: Option<String>,
}

fn sanitize_room_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else if ch.is_whitespace() && !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= 64 {
            break;
        }
    }
    out.trim_matches('-').to_string()
}

fn resolve_access_duration_secs(req: &HttpRequest) -> i64 {
    crate::pages::auth::resolve_payment_config(
        req.app_data::<web::Data<crate::auth::payment::PaymentConfig>>()
            .cloned(),
    )
    .access_duration_secs
}

fn resolve_active_paid_wallet(req: &HttpRequest) -> Option<String> {
    let app_ctx = req.app_data::<web::Data<AppCtx>>()?;
    let token = crate::pages::auth::extract_session_token(req)?;
    let conn = app_ctx.pool.get().ok()?;
    let now_unix = chrono::Utc::now().timestamp();
    let access_duration_secs = resolve_access_duration_secs(req);
    let wallet = crate::auth::db::get_valid_session_wallet(&conn, &token, now_unix).ok()??;
    let profile =
        crate::auth::db::get_wallet_profile(&conn, &wallet, now_unix, access_duration_secs).ok()?;
    if profile.has_active_access {
        Some(wallet)
    } else {
        None
    }
}

async fn render_chat_forbidden(req: HttpRequest) -> Result<HttpResponse> {
    let ctx = Context::new();
    utils::render_with_status(req, StatusCode::FORBIDDEN, "chat_forbidden.html", &ctx).await
}

fn redirect_with_query(origin: &str, path: &str, query: &str) -> HttpResponse {
    let location = if query.is_empty() {
        format!("{origin}{path}")
    } else {
        format!("{origin}{path}?{query}")
    };
    HttpResponse::MovedPermanently()
        .insert_header((header::LOCATION, location))
        .finish()
}

#[route("/chat", method = "GET", method = "HEAD")]
pub async fn legacy_chat_landing_redirect_handler(req: HttpRequest) -> HttpResponse {
    let origin = super::domains::chat_redirect_origin_for_req(&req);
    redirect_with_query(&origin, "/", req.query_string())
}

#[route("/chat/private/{room_id}", method = "GET", method = "HEAD")]
pub async fn legacy_chat_private_room_redirect_handler(
    req: HttpRequest,
    room_id: web::Path<String>,
) -> HttpResponse {
    let origin = super::domains::chat_redirect_origin_for_req(&req);
    let room = room_id.into_inner();
    redirect_with_query(&origin, &format!("/private/{room}"), req.query_string())
}

#[route("/chat/{room_id}", method = "GET", method = "HEAD")]
pub async fn legacy_chat_room_redirect_handler(
    req: HttpRequest,
    room_id: web::Path<String>,
) -> HttpResponse {
    let origin = super::domains::chat_redirect_origin_for_req(&req);
    let room = room_id.into_inner();
    redirect_with_query(&origin, &format!("/public/{room}"), req.query_string())
}

#[route("/", method = "GET", method = "HEAD")]
pub async fn chat_landing_page_handler(
    req: HttpRequest,
    query: web::Query<ChatLandingQuery>,
    payment_cfg: Option<web::Data<crate::auth::payment::PaymentConfig>>,
) -> Result<HttpResponse> {
    let target_room = query
        .room
        .as_deref()
        .map(sanitize_room_slug)
        .unwrap_or_default();
    if !target_room.is_empty() && resolve_active_paid_wallet(&req).is_some() {
        return Ok(HttpResponse::SeeOther()
            .insert_header((header::LOCATION, format!("/public/{target_room}")))
            .finish());
    }
    let config = crate::pages::auth::resolve_payment_config(payment_cfg);
    let mut ctx = Context::new();
    ctx.insert("featured_rooms", PUBLIC_CHAT_ROOMS);
    ctx.insert("target_room", &target_room);
    ctx.insert("bundle_name", "chat");
    ctx.insert("payment_chain_id", &config.chain_id);
    ctx.insert("payment_chain_name", &config.chain_name());
    ctx.insert("payment_amount_eth", &config.min_payment_eth_amount());
    ctx.insert("payment_amount_display", &config.min_payment_eth_display());
    ctx.insert("payment_min_wei_hex", &config.min_payment_wei_hex());
    ctx.insert("payment_access_duration_secs", &config.access_duration_secs);
    ctx.insert(
        "payment_access_duration_display",
        &config.access_duration_display(),
    );
    ctx.insert("payment_recipient", &config.recipient_address);
    utils::render(req, "chat_landing.html", &ctx).await
}

#[route("/private/{room_id}", method = "GET", method = "HEAD")]
pub async fn chat_private_room_page_handler(
    req: HttpRequest,
    room_id: web::Path<String>,
) -> Result<HttpResponse> {
    let room = room_id.into_inner();
    let Some(wallet) = resolve_active_paid_wallet(&req) else {
        return Ok(HttpResponse::SeeOther()
            .insert_header((header::LOCATION, "/"))
            .finish());
    };
    let app_ctx = req
        .app_data::<web::Data<AppCtx>>()
        .ok_or_else(|| actix_web::error::ErrorInternalServerError("app context is missing"))?;
    let conn = app_ctx.pool.get().map_err(|err| {
        warn!(
            "event=chat_error room_slug={} sender_id={} code=INTERNAL error={:?}",
            room, wallet, err
        );
        actix_web::error::ErrorInternalServerError("Database connection pool unavailable.")
    })?;
    let access = match crate::chat::db::check_room_access(&conn, &room, &wallet) {
        Ok(access) => access,
        Err(err) => {
            warn!(
                "event=chat_error room_slug={} sender_id={} code={} error={:?}",
                room,
                wallet,
                err.code(),
                err
            );
            return render_chat_forbidden(req).await;
        }
    };
    drop(conn);

    let crate::chat::db::RoomAccess::PrivateMember { peer_nickname, .. } = access else {
        return render_chat_forbidden(req).await;
    };

    let mut ctx = Context::new();
    ctx.insert("is_public_room", &false);
    ctx.insert("is_private_room", &true);
    if let Some(nick) = peer_nickname {
        ctx.insert("peer_nickname", &nick);
    }
    ctx.insert("room_id", &room);
    ctx.insert("bundle_name", "chat");
    utils::render(req, "chat.html", &ctx).await
}

#[route("/public/{room_id}", method = "GET", method = "HEAD")]
pub async fn chat_room_page_handler(
    req: HttpRequest,
    room_id: web::Path<String>,
) -> Result<HttpResponse> {
    let room = room_id.into_inner();
    let Some(wallet) = resolve_active_paid_wallet(&req) else {
        let slug = sanitize_room_slug(&room);
        let location = if slug.is_empty() {
            "/".to_string()
        } else {
            format!("/?room={slug}")
        };
        return Ok(HttpResponse::SeeOther()
            .insert_header((header::LOCATION, location))
            .finish());
    };
    let app_ctx = req
        .app_data::<web::Data<AppCtx>>()
        .ok_or_else(|| actix_web::error::ErrorInternalServerError("app context is missing"))?;
    let conn = app_ctx.pool.get().map_err(|err| {
        warn!(
            "event=chat_error room_slug={} sender_id={} code=INTERNAL error={:?}",
            room, wallet, err
        );
        actix_web::error::ErrorInternalServerError("Database connection pool unavailable.")
    })?;
    let access = match crate::chat::db::check_room_access(&conn, &room, &wallet) {
        Ok(access) => access,
        Err(err) => {
            warn!(
                "event=chat_error room_slug={} sender_id={} code={} error={:?}",
                room,
                wallet,
                err.code(),
                err
            );
            return render_chat_forbidden(req).await;
        }
    };
    drop(conn);

    if !matches!(access, crate::chat::db::RoomAccess::Public) {
        return render_chat_forbidden(req).await;
    }

    let mut ctx = Context::new();
    ctx.insert("is_public_room", &is_public_chat_room(&room));
    ctx.insert("is_private_room", &false);
    ctx.insert("room_id", &room);
    ctx.insert("bundle_name", "chat");
    utils::render(req, "chat.html", &ctx).await
}

#[get("/ws/chat")]
pub async fn chat_ws_page_handler(
    req: HttpRequest,
    stream: web::Payload,
) -> Result<HttpResponse, Error> {
    let origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    let Some(origin) = origin else {
        warn!(
            "event=chat_error room_slug=none sender_id=null code=FORBIDDEN_ORIGIN request_id=null error=missing_origin"
        );
        return Err(actix_web::error::ErrorForbidden("Origin is required."));
    };
    if !chat_service::is_allowed_origin(origin) {
        warn!(
            "event=chat_error room_slug=none sender_id=null code=FORBIDDEN_ORIGIN request_id=null error=origin_not_allowed origin={}",
            origin
        );
        return Err(actix_web::error::ErrorForbidden("Origin is not allowed."));
    }
    let app_ctx = req
        .app_data::<web::Data<AppCtx>>()
        .cloned()
        .ok_or_else(|| actix_web::error::ErrorInternalServerError("app context is missing"))?;
    let Some(session_token) = crate::pages::auth::extract_session_token(&req) else {
        warn!(
            "event=chat_error room_slug=none sender_id=null code=UNAUTHORIZED request_id=null error=missing_session_token"
        );
        return Err(actix_web::error::ErrorUnauthorized(
            "Valid session cookie is required.",
        ));
    };

    let conn = app_ctx.pool.get().map_err(|err| {
        warn!(
            "event=chat_error room_slug=none sender_id=null code=INTERNAL request_id=null error={:?}",
            err
        );
        actix_web::error::ErrorInternalServerError("Database connection pool unavailable.")
    })?;

    let now_unix = chrono::Utc::now().timestamp();
    let sender_id = match crate::auth::db::get_valid_session_wallet(&conn, &session_token, now_unix)
    {
        Ok(Some(wallet)) => wallet,
        Ok(None) => {
            warn!(
                "event=chat_error room_slug=none sender_id=null code=UNAUTHORIZED request_id=null error=invalid_or_expired_session"
            );
            return Err(actix_web::error::ErrorUnauthorized(
                "Session is invalid or expired.",
            ));
        }
        Err(err) => {
            warn!(
                "event=chat_error room_slug=none sender_id=null code={} request_id=null error={:?}",
                err.code(),
                err
            );
            return Err(actix_web::error::ErrorInternalServerError(
                "Failed to verify session.",
            ));
        }
    };

    let access_duration_secs = resolve_access_duration_secs(&req);
    let profile = match crate::auth::db::get_wallet_profile(
        &conn,
        &sender_id,
        now_unix,
        access_duration_secs,
    ) {
        Ok(profile) => profile,
        Err(err) => {
            warn!(
                "event=chat_error room_slug=none sender_id={} code={} request_id=null error={:?}",
                &sender_id,
                err.code(),
                err
            );
            return Err(actix_web::error::ErrorInternalServerError(
                "Failed to load wallet profile.",
            ));
        }
    };
    drop(conn);

    if !profile.has_active_access {
        warn!(
            "event=chat_error room_slug=none sender_id={} code=PAYMENT_REQUIRED request_id=null error=paid_access_required",
            &sender_id
        );
        return Err(actix_web::error::ErrorForbidden(
            "Active paid access is required.",
        ));
    }

    ws::WsResponseBuilder::new(
        ChatWs {
            app_ctx,
            sender_id,
            session_token,
            access_duration_secs,
            session: ChatSessionState::new(),
            joined_rooms: std::collections::HashSet::new(),
            join_seq: 0,
            left_room_seq: std::collections::HashMap::new(),
            is_registered: false,
            uploads: UploadSessionState::new(),
            hb: std::time::Instant::now(),
        },
        &req,
        stream,
    )
    .frame_size(chat_service::WS_FRAME_MAX_BYTES)
    .start()
}

#[cfg(test)]
mod tests;
