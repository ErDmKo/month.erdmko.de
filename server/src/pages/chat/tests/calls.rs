use super::helpers::*;
use crate::chat::calls_actor::set_test_ring_timeout_for_wallet;
use crate::generated::chat::{CallEndReason, server_frame};

macro_rules! connect_paid_ws {
    ($addr:expr, $nick:expr) => {{
        let norm = ($nick).trim().to_ascii_lowercase();
        let wallet = wallet_for_addr($addr, &norm);
        let cookie = issue_paid_cookie_for_addr($addr, &norm);
        let (_resp, ws) = awc::Client::new()
            .ws(format!("ws://{}/ws/chat", $addr))
            .set_header("Origin", "http://localhost:8080")
            .set_header("Cookie", cookie)
            .connect()
            .await
            .expect("WS connect should succeed");
        (wallet, ws)
    }};
}

async fn assert_no_binary_frame<S>(socket: &mut S, wait: Duration)
where
    S: Stream<Item = Result<awc::ws::Frame, awc::error::WsProtocolError>> + Unpin,
{
    let received = actix_web::rt::time::timeout(wait, socket.next()).await;
    match received {
        Err(_) => {} // Expected timeout: no frame arrived.
        Ok(Some(Ok(awc::ws::Frame::Binary(bytes)))) => {
            panic!(
                "expected no binary frame, but received {:?}",
                decode_frame(&bytes)
            );
        }
        Ok(other) => {
            panic!("expected timeout (no frame), got {other:?}");
        }
    }
}

#[actix_web::test]
async fn call_happy_path_creates_private_room_and_enforces_acl() {
    let ctx = setup_ctx();
    let (addr, handle) = spawn_server!(ctx.clone());

    let (alice, mut ws_alice) = connect_paid_ws!(addr, "alice");
    let (bob, mut ws_bob) = connect_paid_ws!(addr, "bob");
    let (_charlie, mut ws_charlie) = connect_paid_ws!(addr, "charlie");

    // 1. Alice initiates call to Bob (using uppercase to verify normalization).
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-init", &bob.to_ascii_uppercase()).into(),
        ))
        .await
        .unwrap();

    let ringing = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallRinging(r) => r,
        other => panic!("expected CallRinging, got {other:?}"),
    };
    assert_eq!(ringing.request_id, "req-init");
    assert!(ringing.call_id > 0);
    assert_eq!(ringing.target_wallet, bob);

    let incoming = match read_next_binary(&mut ws_bob).await {
        server_frame::Payload::CallIncoming(i) => i,
        other => panic!("expected CallIncoming, got {other:?}"),
    };
    assert_eq!(incoming.call_id, ringing.call_id);
    assert_eq!(incoming.caller_wallet, alice);

    // 2. Bob accepts the call.
    ws_bob
        .send(awc::ws::Message::Binary(
            encode_call_accept("req-accept", incoming.call_id).into(),
        ))
        .await
        .unwrap();

    let bob_accepted = match read_next_binary(&mut ws_bob).await {
        server_frame::Payload::CallAccepted(a) => a,
        other => panic!("expected Bob CallAccepted, got {other:?}"),
    };
    assert_eq!(bob_accepted.request_id, "req-accept");
    assert_eq!(bob_accepted.call_id, ringing.call_id);
    assert_eq!(bob_accepted.peer_wallet, alice);
    assert_eq!(bob_accepted.room_slug.len(), 32);

    let alice_accepted = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallAccepted(a) => a,
        other => panic!("expected Alice CallAccepted, got {other:?}"),
    };
    assert_eq!(alice_accepted.call_id, ringing.call_id);
    assert_eq!(alice_accepted.room_slug, bob_accepted.room_slug);
    assert_eq!(alice_accepted.peer_wallet, bob);

    // 3. Both Alice and Bob can join the created private room; Charlie gets FORBIDDEN.
    let slug = bob_accepted.room_slug.clone();
    ws_alice
        .send(awc::ws::Message::Binary(encode_join("j-a", &slug).into()))
        .await
        .unwrap();
    let joined_a = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::Joined(j) => j,
        other => panic!("expected Alice Joined, got {other:?}"),
    };
    assert_eq!(joined_a.room_slug, slug);

    ws_bob
        .send(awc::ws::Message::Binary(encode_join("j-b", &slug).into()))
        .await
        .unwrap();
    let joined_b = match read_next_binary(&mut ws_bob).await {
        server_frame::Payload::Joined(j) => j,
        other => panic!("expected Bob Joined, got {other:?}"),
    };
    assert_eq!(joined_b.room_id, joined_a.room_id);

    ws_charlie
        .send(awc::ws::Message::Binary(encode_join("j-c", &slug).into()))
        .await
        .unwrap();
    let err_c = unwrap_error(read_next_binary(&mut ws_charlie).await);
    assert_eq!(err_c.code, "FORBIDDEN");

    handle.stop(true).await;
}

#[actix_web::test]
async fn call_returns_not_registered_offline_and_busy() {
    let ctx = setup_ctx();
    let (addr, handle) = spawn_server!(ctx.clone());

    let (_alice, mut ws_alice) = connect_paid_ws!(addr, "alice");
    let (bob, mut ws_bob) = connect_paid_ws!(addr, "bob");
    let (carol, mut ws_carol) = connect_paid_ws!(addr, "carol");

    // 1. Unregistered / unpaid target wallet -> CALL_END_REASON_NOT_REGISTERED.
    let stranger = wallet_for_addr(addr, "unregistered_stranger");
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-unreg", &stranger).into(),
        ))
        .await
        .unwrap();
    let ended_unreg = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallEnded(e) => e,
        other => panic!("expected CallEnded(NOT_REGISTERED), got {other:?}"),
    };
    assert_eq!(ended_unreg.request_id, "req-unreg");
    assert_eq!(ended_unreg.call_id, 0);
    assert_eq!(ended_unreg.reason, CallEndReason::NotRegistered as i32);

    // 2. Registered paid target who has no open WS -> CALL_END_REASON_OFFLINE.
    let offline_dave = wallet_for_addr(addr, "offline_dave");
    let _ = issue_test_session_cookie_with_nickname(&ctx, &offline_dave, true, Some("dave"));
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-off", &offline_dave).into(),
        ))
        .await
        .unwrap();
    let ended_off = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallEnded(e) => e,
        other => panic!("expected CallEnded(OFFLINE), got {other:?}"),
    };
    assert_eq!(ended_off.request_id, "req-off");
    assert_eq!(ended_off.call_id, 0);
    assert_eq!(ended_off.reason, CallEndReason::Offline as i32);

    // 3. Target already ringing -> CALL_END_REASON_BUSY; caller already ringing -> CALL_ALREADY_ACTIVE.
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-ring-bob", &bob).into(),
        ))
        .await
        .unwrap();
    let ringing = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallRinging(r) => r,
        other => panic!("expected CallRinging, got {other:?}"),
    };
    let _ = read_next_binary(&mut ws_bob).await; // CallIncoming

    // Alice tries calling Carol while already ringing Bob -> CALL_ALREADY_ACTIVE.
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-double", &carol).into(),
        ))
        .await
        .unwrap();
    let active_err = unwrap_error(read_next_binary(&mut ws_alice).await);
    assert_eq!(active_err.code, "CALL_ALREADY_ACTIVE");

    // Carol tries calling Bob while Bob is already ringing -> BUSY.
    ws_carol
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-busy-ring", &bob).into(),
        ))
        .await
        .unwrap();
    let ended_busy = match read_next_binary(&mut ws_carol).await {
        server_frame::Payload::CallEnded(e) => e,
        other => panic!("expected CallEnded(BUSY), got {other:?}"),
    };
    assert_eq!(ended_busy.call_id, 0);
    assert_eq!(ended_busy.reason, CallEndReason::Busy as i32);

    // Cancel Alice->Bob so we can test target busy due to active voice session.
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_cancel("req-cancel", ringing.call_id).into(),
        ))
        .await
        .unwrap();
    let _ = read_next_binary(&mut ws_alice).await;
    let _ = read_next_binary(&mut ws_bob).await;

    // 4. Bob joins voice in a room -> Carol calling Bob receives CALL_END_REASON_BUSY.
    let room = format!("voice-busy-{}", addr.port());
    chat_db::create_room_if_not_exists(&ctx, &room)
        .await
        .unwrap();
    ws_bob
        .send(awc::ws::Message::Binary(encode_join("j-bob", &room).into()))
        .await
        .unwrap();
    let bob_joined = match read_next_binary(&mut ws_bob).await {
        server_frame::Payload::Joined(j) => j,
        other => panic!("expected Joined, got {other:?}"),
    };
    let _ = read_next_binary(&mut ws_bob).await; // history
    ws_bob
        .send(awc::ws::Message::Binary(
            encode_voice_join("vj-bob", bob_joined.room_id).into(),
        ))
        .await
        .unwrap();
    let _ = find_binary(&mut ws_bob, 5, |f| {
        matches!(f, server_frame::Payload::VoiceState(_))
    })
    .await
    .expect("Bob VoiceState");

    ws_carol
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-busy-voice", &bob).into(),
        ))
        .await
        .unwrap();
    let ended_voice_busy = match read_next_binary(&mut ws_carol).await {
        server_frame::Payload::CallEnded(e) => e,
        other => panic!("expected CallEnded(BUSY) for voice peer, got {other:?}"),
    };
    assert_eq!(ended_voice_busy.reason, CallEndReason::Busy as i32);

    // Bob trying to call Carol while Bob is in voice -> CALL_ALREADY_ACTIVE.
    ws_bob
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-caller-voice", &carol).into(),
        ))
        .await
        .unwrap();
    let caller_voice_err = unwrap_error(read_next_binary(&mut ws_bob).await);
    assert_eq!(caller_voice_err.code, "CALL_ALREADY_ACTIVE");

    handle.stop(true).await;
}

#[actix_web::test]
async fn call_decline_records_persistent_ban_and_reverse_call_clears_it() {
    let ctx = setup_ctx();
    let (addr, handle) = spawn_server!(ctx.clone());

    let (alice, mut ws_alice) = connect_paid_ws!(addr, "alice");
    let (bob, mut ws_bob) = connect_paid_ws!(addr, "bob");

    // 1. Alice calls Bob -> Bob declines.
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-1", &bob).into(),
        ))
        .await
        .unwrap();
    let ringing = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallRinging(r) => r,
        other => panic!("expected CallRinging, got {other:?}"),
    };
    let incoming = match read_next_binary(&mut ws_bob).await {
        server_frame::Payload::CallIncoming(i) => i,
        other => panic!("expected CallIncoming, got {other:?}"),
    };

    ws_bob
        .send(awc::ws::Message::Binary(
            encode_call_decline("req-dec", incoming.call_id).into(),
        ))
        .await
        .unwrap();

    let alice_ended = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallEnded(e) => e,
        other => panic!("expected Alice CallEnded(DECLINED), got {other:?}"),
    };
    assert_eq!(alice_ended.call_id, ringing.call_id);
    assert_eq!(alice_ended.reason, CallEndReason::Declined as i32);

    let bob_ended = match read_next_binary(&mut ws_bob).await {
        server_frame::Payload::CallEnded(e) => e,
        other => panic!("expected Bob CallEnded(DECLINED), got {other:?}"),
    };
    assert_eq!(bob_ended.request_id, "req-dec");
    assert_eq!(bob_ended.reason, CallEndReason::Declined as i32);

    // 2. Ban is persisted in SQLite and silently rejects Alice's retry without ringing Bob.
    {
        let conn = ctx.pool.get().unwrap();
        let now = chrono::Utc::now().timestamp();
        assert!(chat_db::has_active_call_decline_ban(&conn, &alice, &bob, now).unwrap());
    }

    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-retry", &bob).into(),
        ))
        .await
        .unwrap();
    let retry_ended = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallEnded(e) => e,
        other => panic!("expected CallEnded(DECLINED) during 1h ban, got {other:?}"),
    };
    assert_eq!(retry_ended.request_id, "req-retry");
    assert_eq!(retry_ended.call_id, 0);
    assert_eq!(retry_ended.reason, CallEndReason::Declined as i32);
    assert_no_binary_frame(&mut ws_bob, Duration::from_millis(80)).await;

    // 3. Bob calls Alice back -> clears (alice -> bob) ban and rings Alice!
    ws_bob
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-bob-back", &alice).into(),
        ))
        .await
        .unwrap();
    let bob_ringing = match read_next_binary(&mut ws_bob).await {
        server_frame::Payload::CallRinging(r) => r,
        other => panic!("expected Bob CallRinging, got {other:?}"),
    };
    let alice_incoming = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallIncoming(i) => i,
        other => panic!("expected Alice CallIncoming, got {other:?}"),
    };
    assert_eq!(alice_incoming.call_id, bob_ringing.call_id);
    {
        let conn = ctx.pool.get().unwrap();
        let now = chrono::Utc::now().timestamp();
        assert!(!chat_db::has_active_call_decline_ban(&conn, &alice, &bob, now).unwrap());
    }

    // Cleanup active call before server stop.
    ws_bob
        .send(awc::ws::Message::Binary(
            encode_call_cancel("req-bob-cancel", bob_ringing.call_id).into(),
        ))
        .await
        .unwrap();
    let _ = read_next_binary(&mut ws_bob).await;
    let _ = read_next_binary(&mut ws_alice).await;

    handle.stop(true).await;
}

#[actix_web::test]
async fn call_ring_timeout_ends_call_for_both_sides() {
    let ctx = setup_ctx();
    let (addr, handle) = spawn_server!(ctx);

    let (alice, mut ws_alice) = connect_paid_ws!(addr, "alice");
    let (bob, mut ws_bob) = connect_paid_ws!(addr, "bob");

    set_test_ring_timeout_for_wallet(&alice, Some(Duration::from_millis(120)));

    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-timeout", &bob).into(),
        ))
        .await
        .unwrap();
    let ringing = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallRinging(r) => r,
        other => panic!("expected CallRinging, got {other:?}"),
    };
    let incoming = match read_next_binary(&mut ws_bob).await {
        server_frame::Payload::CallIncoming(i) => i,
        other => panic!("expected CallIncoming, got {other:?}"),
    };
    assert_eq!(incoming.call_id, ringing.call_id);

    let alice_timeout = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallEnded(e) => e,
        other => panic!("expected Alice CallEnded(TIMEOUT), got {other:?}"),
    };
    assert_eq!(alice_timeout.call_id, ringing.call_id);
    assert_eq!(alice_timeout.reason, CallEndReason::Timeout as i32);

    let bob_timeout = match read_next_binary(&mut ws_bob).await {
        server_frame::Payload::CallEnded(e) => e,
        other => panic!("expected Bob CallEnded(TIMEOUT), got {other:?}"),
    };
    assert_eq!(bob_timeout.call_id, ringing.call_id);
    assert_eq!(bob_timeout.reason, CallEndReason::Timeout as i32);

    // Accepting after timeout must fail with CALL_NOT_FOUND.
    ws_bob
        .send(awc::ws::Message::Binary(
            encode_call_accept("req-late", ringing.call_id).into(),
        ))
        .await
        .unwrap();
    let late_err = unwrap_error(read_next_binary(&mut ws_bob).await);
    assert_eq!(late_err.code, "CALL_NOT_FOUND");

    set_test_ring_timeout_for_wallet(&alice, None);
    handle.stop(true).await;
}

#[actix_web::test]
async fn call_glare_matches_both_users_into_single_private_room() {
    let ctx = setup_ctx();
    let (addr, handle) = spawn_server!(ctx);

    let (alice, mut ws_alice) = connect_paid_ws!(addr, "alice");
    let (bob, mut ws_bob_1) = connect_paid_ws!(addr, "bob");
    let (_bob2, mut ws_bob_2) = connect_paid_ws!(addr, "bob");

    // Alice calls Bob first.
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-a", &bob).into(),
        ))
        .await
        .unwrap();
    let ringing = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallRinging(r) => r,
        other => panic!("expected CallRinging, got {other:?}"),
    };
    let _ = read_next_binary(&mut ws_bob_1).await; // CallIncoming
    let _ = read_next_binary(&mut ws_bob_2).await; // CallIncoming

    // Instead of Accept, Bob simultaneously initiates a call to Alice (glare!).
    ws_bob_1
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-b-glare", &alice).into(),
        ))
        .await
        .unwrap();

    let bob_acc = match read_next_binary(&mut ws_bob_1).await {
        server_frame::Payload::CallAccepted(a) => a,
        other => panic!("expected Bob1 CallAccepted on glare, got {other:?}"),
    };
    assert_eq!(bob_acc.request_id, "req-b-glare");
    assert_eq!(bob_acc.call_id, ringing.call_id);
    assert_eq!(bob_acc.peer_wallet, alice);

    let alice_acc = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallAccepted(a) => a,
        other => panic!("expected Alice CallAccepted on glare, got {other:?}"),
    };
    assert_eq!(alice_acc.call_id, ringing.call_id);
    assert_eq!(alice_acc.room_slug, bob_acc.room_slug);
    assert_eq!(alice_acc.peer_wallet, bob);

    let bob2_dismiss = match read_next_binary(&mut ws_bob_2).await {
        server_frame::Payload::CallEnded(e) => e,
        other => panic!("expected Bob2 HANDLED_ELSEWHERE on glare, got {other:?}"),
    };
    assert_eq!(bob2_dismiss.call_id, ringing.call_id);
    assert_eq!(bob2_dismiss.reason, CallEndReason::HandledElsewhere as i32);

    handle.stop(true).await;
}

#[actix_web::test]
async fn call_multi_tab_callee_dismisses_sibling_tab_and_prevents_double_accept() {
    let ctx = setup_ctx();
    let (addr, handle) = spawn_server!(ctx);

    let (alice, mut ws_alice) = connect_paid_ws!(addr, "alice");
    let (bob, mut ws_bob_1) = connect_paid_ws!(addr, "bob");
    let (_bob2, mut ws_bob_2) = connect_paid_ws!(addr, "bob");

    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-multi", &bob).into(),
        ))
        .await
        .unwrap();
    let ringing = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallRinging(r) => r,
        other => panic!("expected CallRinging, got {other:?}"),
    };
    let inc1 = match read_next_binary(&mut ws_bob_1).await {
        server_frame::Payload::CallIncoming(i) => i,
        other => panic!("expected Bob1 CallIncoming, got {other:?}"),
    };
    let inc2 = match read_next_binary(&mut ws_bob_2).await {
        server_frame::Payload::CallIncoming(i) => i,
        other => panic!("expected Bob2 CallIncoming, got {other:?}"),
    };
    assert_eq!(inc1.call_id, ringing.call_id);
    assert_eq!(inc2.call_id, ringing.call_id);
    assert_eq!(inc1.caller_wallet, alice);

    // Tab 1 accepts -> Tab 2 receives HANDLED_ELSEWHERE.
    ws_bob_1
        .send(awc::ws::Message::Binary(
            encode_call_accept("req-acc-1", ringing.call_id).into(),
        ))
        .await
        .unwrap();
    let acc1 = match read_next_binary(&mut ws_bob_1).await {
        server_frame::Payload::CallAccepted(a) => a,
        other => panic!("expected Bob1 CallAccepted, got {other:?}"),
    };
    let _ = read_next_binary(&mut ws_alice).await; // CallAccepted
    let dismissed = match read_next_binary(&mut ws_bob_2).await {
        server_frame::Payload::CallEnded(e) => e,
        other => panic!("expected Bob2 CallEnded(HANDLED_ELSEWHERE), got {other:?}"),
    };
    assert_eq!(dismissed.call_id, ringing.call_id);
    assert_eq!(dismissed.reason, CallEndReason::HandledElsewhere as i32);
    assert!(!acc1.room_slug.is_empty());

    // Tab 2 trying to accept the same call_id gets CALL_NOT_FOUND.
    ws_bob_2
        .send(awc::ws::Message::Binary(
            encode_call_accept("req-acc-2", ringing.call_id).into(),
        ))
        .await
        .unwrap();
    let dup_err = unwrap_error(read_next_binary(&mut ws_bob_2).await);
    assert_eq!(dup_err.code, "CALL_NOT_FOUND");

    handle.stop(true).await;
}

#[actix_web::test]
async fn call_disconnect_cancels_when_caller_origin_closes_even_with_second_tab_open() {
    let ctx = setup_ctx();
    let (addr, handle) = spawn_server!(ctx);

    let (_alice, mut ws_alice_1) = connect_paid_ws!(addr, "alice");
    let (_alice2, ws_alice_2) = connect_paid_ws!(addr, "alice");
    let (bob, mut ws_bob) = connect_paid_ws!(addr, "bob");

    // Alice initiates from Tab 1. Only Tab 1 receives CallRinging.
    ws_alice_1
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-disc-1", &bob).into(),
        ))
        .await
        .unwrap();
    let ringing = match read_next_binary(&mut ws_alice_1).await {
        server_frame::Payload::CallRinging(r) => r,
        other => panic!("expected CallRinging, got {other:?}"),
    };
    let _ = read_next_binary(&mut ws_bob).await; // CallIncoming

    // Closing Alice's non-originating Tab 2 must NOT cancel the call.
    drop(ws_alice_2);
    assert_no_binary_frame(&mut ws_bob, Duration::from_millis(80)).await;

    // Re-open a fresh Tab 3 for Alice so she is still online on another tab, then close Tab 1!
    let (_alice3, mut ws_alice_3) = connect_paid_ws!(addr, "alice");
    ws_alice_1.close().await.unwrap();
    drop(ws_alice_1);

    // Because Tab 1 (caller_origin) closed, the entire call MUST be canceled immediately.
    let bob_canceled = match read_next_binary(&mut ws_bob).await {
        server_frame::Payload::CallEnded(e) => e,
        other => panic!("expected Bob CallEnded(CANCELED), got {other:?}"),
    };
    assert_eq!(bob_canceled.call_id, ringing.call_id);
    assert_eq!(bob_canceled.reason, CallEndReason::Canceled as i32);

    // Now test callee disconnect: Alice (Tab 3) calls Bob, Bob closes his only tab -> Alice gets OFFLINE.
    ws_alice_3
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-disc-2", &bob).into(),
        ))
        .await
        .unwrap();
    let ringing2 = match read_next_binary(&mut ws_alice_3).await {
        server_frame::Payload::CallRinging(r) => r,
        other => panic!("expected CallRinging 2, got {other:?}"),
    };
    let _ = read_next_binary(&mut ws_bob).await; // CallIncoming

    ws_bob.close().await.unwrap();
    drop(ws_bob);

    let alice_offline = match read_next_binary(&mut ws_alice_3).await {
        server_frame::Payload::CallEnded(e) => e,
        other => panic!("expected Alice CallEnded(OFFLINE), got {other:?}"),
    };
    assert_eq!(alice_offline.call_id, ringing2.call_id);
    assert_eq!(alice_offline.reason, CallEndReason::Offline as i32);

    handle.stop(true).await;
}

#[actix_web::test]
async fn call_rejects_third_party_actions_validation_errors_and_burst_rate_limit() {
    let ctx = setup_ctx();
    let (addr, handle) = spawn_server!(ctx);

    let (alice, mut ws_alice) = connect_paid_ws!(addr, "alice");
    let (bob, mut ws_bob) = connect_paid_ws!(addr, "bob");
    let (_charlie, mut ws_charlie) = connect_paid_ws!(addr, "charlie");

    // 1. Self-call & malformed wallet -> VALIDATION_ERROR (does not burn burst budget).
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-self", &alice).into(),
        ))
        .await
        .unwrap();
    assert_eq!(
        unwrap_error(read_next_binary(&mut ws_alice).await).code,
        "VALIDATION_ERROR"
    );

    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-bad", "not-a-wallet").into(),
        ))
        .await
        .unwrap();
    assert_eq!(
        unwrap_error(read_next_binary(&mut ws_alice).await).code,
        "VALIDATION_ERROR"
    );

    // 2. Active call between Alice and Bob: Charlie gets FORBIDDEN for accept/decline/cancel.
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-1", &bob).into(),
        ))
        .await
        .unwrap();
    let ringing = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::CallRinging(r) => r,
        other => panic!("expected CallRinging, got {other:?}"),
    };
    let _ = read_next_binary(&mut ws_bob).await; // CallIncoming

    for frame in [
        encode_call_accept("c-acc", ringing.call_id),
        encode_call_decline("c-dec", ringing.call_id),
        encode_call_cancel("c-can", ringing.call_id),
    ] {
        ws_charlie
            .send(awc::ws::Message::Binary(frame.into()))
            .await
            .unwrap();
        assert_eq!(
            unwrap_error(read_next_binary(&mut ws_charlie).await).code,
            "FORBIDDEN"
        );
    }

    // Alice cannot accept or decline her own outgoing call; Bob cannot cancel Alice's call.
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_accept("a-acc", ringing.call_id).into(),
        ))
        .await
        .unwrap();
    assert_eq!(
        unwrap_error(read_next_binary(&mut ws_alice).await).code,
        "FORBIDDEN"
    );

    ws_bob
        .send(awc::ws::Message::Binary(
            encode_call_cancel("b-can", ringing.call_id).into(),
        ))
        .await
        .unwrap();
    assert_eq!(
        unwrap_error(read_next_binary(&mut ws_bob).await).code,
        "FORBIDDEN"
    );

    // Cancel Alice->Bob cleanly.
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_cancel("a-can", ringing.call_id).into(),
        ))
        .await
        .unwrap();
    let _ = read_next_binary(&mut ws_alice).await;
    let _ = read_next_binary(&mut ws_bob).await;

    // 3. Per-caller burst limit: Alice already made 1 initiate above; 4 more succeed, 6th hits RATE_LIMITED.
    let stranger = wallet_for_addr(addr, "burst_target");
    for i in 2..=5 {
        ws_alice
            .send(awc::ws::Message::Binary(
                encode_call_initiate(&format!("req-{i}"), &stranger).into(),
            ))
            .await
            .unwrap();
        match read_next_binary(&mut ws_alice).await {
            server_frame::Payload::CallEnded(e) => {
                assert_eq!(e.reason, CallEndReason::NotRegistered as i32);
            }
            other => panic!("expected CallEnded on attempt {i}, got {other:?}"),
        }
    }

    ws_alice
        .send(awc::ws::Message::Binary(
            encode_call_initiate("req-6-burst", &stranger).into(),
        ))
        .await
        .unwrap();
    assert_eq!(
        unwrap_error(read_next_binary(&mut ws_alice).await).code,
        "RATE_LIMITED"
    );

    handle.stop(true).await;
}
