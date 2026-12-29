use actix_web_actors::ws;
use log::warn;

use crate::chat::service::{self as chat_service, ClientEvent::*};
use crate::pages::chat::chat_actor::ChatWs;

impl ChatWs {
    pub(crate) fn on_binary(&mut self, bytes: &[u8], ctx: &mut ws::WebsocketContext<Self>) {
        if bytes.is_empty() {
            Self::send_error(
                None,
                &self.sender_id,
                ctx,
                None,
                "BAD_PAYLOAD",
                "Empty frame.",
            );
            return;
        }
        if !chat_service::is_valid_binary_payload_size(bytes.len()) {
            Self::send_error(
                None,
                &self.sender_id,
                ctx,
                None,
                "BAD_PAYLOAD",
                "Payload exceeds limit.",
            );
            return;
        }

        let event = match chat_service::parse_client_event(bytes) {
            Ok(e) => e,
            Err(err) => {
                warn!(
                    "event=chat_error room_id=0 sender_id={} code={} request_id=null error={:?} details={:?}",
                    self.sender_id,
                    err.code(),
                    err,
                    err.details()
                );
                Self::send_error(None, &self.sender_id, ctx, None, err.code(), err.message());
                return;
            }
        };

        match event {
            Join {
                request_id,
                room_slug,
            } => self.on_join(request_id, room_slug, ctx),
            LeaveRoom {
                request_id,
                room_id,
            } => self.on_leave_room(request_id, room_id, ctx),
            Message {
                request_id,
                room_id,
                body,
            } => self.on_message(request_id, room_id, body, ctx),
            Delete {
                request_id,
                room_id,
                message_id,
            } => self.on_delete(request_id, room_id, message_id, ctx),
            UploadStart {
                request_id,
                room_id,
                message_id,
                filename,
                size,
                mime_type,
            } => {
                self.on_upload_start(
                    request_id, room_id, message_id, filename, size, mime_type, ctx,
                );
            }
            UploadEnd {
                request_id,
                upload_id,
            } => self.on_upload_end(request_id, upload_id, ctx),
            DownloadRequest {
                request_id,
                room_id,
                attachment_id,
            } => {
                self.on_download_request(request_id, room_id, attachment_id, ctx);
            }
            UploadChunk {
                upload_id,
                index,
                data,
            } => {
                if self.joined_rooms.is_empty() {
                    Self::send_error(
                        None,
                        &self.sender_id,
                        ctx,
                        None,
                        "NOT_IN_ROOM",
                        "Join a room before uploading chunks.",
                    );
                    return;
                }
                if !self.verify_active_token(None, None, ctx) {
                    return;
                }
                if let Err(code) = self.uploads.add_chunk(upload_id, index, data) {
                    warn!(
                        "event=attachment_error code={} sender_id={} upload_id={}",
                        code, self.sender_id, upload_id,
                    );
                    Self::send_error(None, &self.sender_id, ctx, None, code, "Chunk rejected.");
                }
            }
            VoiceJoin {
                request_id,
                room_id,
            } => self.on_voice_join(request_id, room_id, ctx),
            VoiceLeave {
                request_id,
                room_id,
            } => self.on_voice_leave(request_id, room_id, ctx),
            VoiceOffer { request_id, sdp } => self.on_voice_offer(request_id, sdp, ctx),
            VoiceIce {
                request_id,
                candidate,
                sdp_mid,
                sdp_mline_idx,
            } => self.on_voice_ice(request_id, candidate, sdp_mid, sdp_mline_idx, ctx),
            Ping { request_id } => self.on_ping(request_id, ctx),
            CallInitiate {
                request_id,
                target_wallet,
            } => self.on_call_initiate(request_id, target_wallet, ctx),
            CallAccept {
                request_id,
                call_id,
            } => self.on_call_accept(request_id, call_id, ctx),
            CallDecline {
                request_id,
                call_id,
            } => self.on_call_decline(request_id, call_id, ctx),
            CallCancel {
                request_id,
                call_id,
            } => self.on_call_cancel(request_id, call_id, ctx),
        }
    }
}
