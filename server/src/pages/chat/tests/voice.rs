use super::helpers::*;
use crate::generated::chat::server_frame;
use rand::random;

fn ensure_voice_init() {
    crate::voice::init();
    let cfg = crate::voice::VoiceConfig {
        public_ip: "127.0.0.1".to_string(),
        rtp_port_min: 50000,
        rtp_port_max: 50100,
    };
    crate::voice::init_rtc(&cfg);
}

#[actix_web::test]
async fn voice_join_and_leave_broadcasts_state() {
    ensure_voice_init();
    let ctx = setup_ctx();
    let room_slug = format!("voice-test-{}", random::<u64>());
    chat_db::create_room_if_not_exists(&ctx, &room_slug)
        .await
        .unwrap();

    let (addr, handle) = spawn_server!(ctx);
    let (mut ws1, room_id) = ws_join!(addr, room_slug, "alice");
    let (mut ws2, _) = ws_join!(addr, room_slug, "bob");

    ws1.send(awc::ws::Message::Binary(
        encode_voice_join("v1", room_id).into(),
    ))
    .await
    .unwrap();

    let v_state1 = find_binary(&mut ws1, 5, |p| {
        matches!(p, server_frame::Payload::VoiceState(_))
    })
    .await
    .expect("Alice should receive VoiceState on join");

    if let server_frame::Payload::VoiceState(state) = v_state1 {
        assert_eq!(state.room_id, room_id);
        assert_eq!(state.participants.len(), 1);
        assert_eq!(state.participants[0].sender_name, "alice");
    }

    let v_state2 = find_binary(&mut ws2, 5, |p| {
        matches!(p, server_frame::Payload::VoiceState(_))
    })
    .await
    .expect("Bob should receive VoiceState when Alice joins");

    if let server_frame::Payload::VoiceState(state) = v_state2 {
        assert_eq!(state.room_id, room_id);
        assert_eq!(state.participants.len(), 1);
        assert_eq!(state.participants[0].sender_name, "alice");
    }

    ws1.send(awc::ws::Message::Binary(
        encode_voice_leave("v2", room_id).into(),
    ))
    .await
    .unwrap();

    let v_leave_state = find_binary(&mut ws2, 5, |p| {
        matches!(p, server_frame::Payload::VoiceState(_))
    })
    .await
    .expect("Bob should receive updated VoiceState when Alice leaves");

    if let server_frame::Payload::VoiceState(state) = v_leave_state {
        assert_eq!(state.participants.len(), 0);
    }

    handle.stop(true).await;
}

#[actix_web::test]
async fn voice_disconnect_triggers_leave_and_serves_version() {
    ensure_voice_init();
    let ctx = setup_ctx();
    let room_slug = format!("voice-disc-{}", random::<u64>());
    chat_db::create_room_if_not_exists(&ctx, &room_slug)
        .await
        .unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    register_test_ctx(addr, ctx.clone());
    let sctx = ctx.clone();
    let server = HttpServer::new(move || {
        App::new()
            .app_data(sctx.clone())
            .route(
                "/version",
                actix_web::web::get().to(crate::version::version_handler),
            )
            .service(chat_ws_page_handler)
    })
    .workers(2)
    .shutdown_timeout(0)
    .listen(listener)
    .unwrap()
    .run();
    let handle = server.handle();
    actix_web::rt::spawn(server);

    let (mut ws1, room_id) = ws_join!(addr, room_slug, "Alice");
    let (mut ws2, _) = ws_join!(addr, room_slug, "Bob");

    ws1.send(awc::ws::Message::Binary(
        encode_voice_join("v1", room_id).into(),
    ))
    .await
    .unwrap();

    let _ = find_binary(&mut ws2, 5, |p| {
        matches!(p, server_frame::Payload::VoiceState(_))
    })
    .await
    .expect("Bob should receive VoiceState");

    drop(ws1);

    let v_state = find_binary(&mut ws2, 5, |p| {
        if let server_frame::Payload::VoiceState(s) = p {
            s.participants.is_empty()
        } else {
            false
        }
    })
    .await
    .expect("Bob should receive empty VoiceState after Alice disconnects");

    if let server_frame::Payload::VoiceState(state) = v_state {
        assert!(state.participants.is_empty());
    }

    let client = awc::Client::default();
    let res = client
        .get(format!("http://{}/version", addr))
        .timeout(Duration::from_millis(500))
        .send()
        .await
        .expect("version request should not timeout during/after voice leave");
    assert_eq!(res.status(), actix_web::http::StatusCode::OK);

    handle.stop(true).await;
}

#[actix_web::test]
async fn voice_room_full_rejects_and_rolls_back() {
    ensure_voice_init();
    let ctx = setup_ctx();
    let room_slug = format!("voice-full-{}", random::<u64>());
    let room_id = chat_db::create_room_if_not_exists(&ctx, &room_slug)
        .await
        .unwrap();

    let (addr, handle) = spawn_server!(ctx);
    let mut sockets = Vec::new();

    for i in 0..8 {
        let nick = format!("User{}", i);
        let (mut ws, joined_id) = ws_join!(addr, room_slug, &nick);
        assert_eq!(joined_id, room_id);
        ws.send(awc::ws::Message::Binary(
            encode_voice_join("v-join", room_id).into(),
        ))
        .await
        .unwrap();
        let _ = find_binary(&mut ws, 5, |p| {
            matches!(p, server_frame::Payload::VoiceState(_))
        })
        .await
        .expect("Participant should join voice");
        sockets.push(ws);
    }

    let (mut ws9, _) = ws_join!(addr, room_slug, "User9");
    ws9.send(awc::ws::Message::Binary(
        encode_voice_join("v-join-9", room_id).into(),
    ))
    .await
    .unwrap();

    let err = find_binary(&mut ws9, 5, |p| {
        matches!(p, server_frame::Payload::VoiceError(_))
    })
    .await
    .expect("9th participant should receive VoiceError");

    if let server_frame::Payload::VoiceError(e) = err {
        assert_eq!(e.code, "VOICE_ROOM_FULL");
        assert_eq!(e.request_id, "v-join-9");
        assert_eq!(e.room_id, room_id);
    }

    handle.stop(true).await;
}

#[actix_web::test]
async fn multi_tab_voice_join_leave_and_chat_messaging() {
    ensure_voice_init();
    let ctx = setup_ctx();
    let room_slug = format!("voice-multi-tab-{}", random::<u64>());
    chat_db::create_room_if_not_exists(&ctx, &room_slug)
        .await
        .unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    register_test_ctx(addr, ctx.clone());
    let sctx = ctx.clone();
    let server = HttpServer::new(move || {
        App::new()
            .app_data(sctx.clone())
            .route(
                "/version",
                actix_web::web::get().to(crate::version::version_handler),
            )
            .service(chat_ws_page_handler)
    })
    .workers(2)
    .shutdown_timeout(0)
    .listen(listener)
    .unwrap()
    .run();
    let handle = server.handle();
    actix_web::rt::spawn(server);

    let (mut tab1, room_id) = ws_join!(addr, room_slug, "UserTab1");
    let (mut tab2, _) = ws_join!(addr, room_slug, "UserTab2");

    tab1.send(awc::ws::Message::Binary(
        encode_voice_join("v1", room_id).into(),
    ))
    .await
    .unwrap();
    let _ = find_binary(&mut tab1, 5, |p| {
        matches!(p, server_frame::Payload::VoiceState(_))
    })
    .await
    .expect("Tab1 receives voice state");

    tab2.send(awc::ws::Message::Binary(
        encode_voice_join("v2", room_id).into(),
    ))
    .await
    .unwrap();
    let _ = find_binary(&mut tab2, 5, |p| {
        matches!(p, server_frame::Payload::VoiceState(_))
    })
    .await
    .expect("Tab2 receives voice state");

    tab2.send(awc::ws::Message::Binary(
        encode_voice_leave("v3", room_id).into(),
    ))
    .await
    .unwrap();
    let _ = find_binary(&mut tab1, 5, |p| {
        if let server_frame::Payload::VoiceState(s) = p {
            s.participants.len() == 1
        } else {
            false
        }
    })
    .await
    .expect("Tab1 sees Tab2 leave voice");

    tab1.send(awc::ws::Message::Binary(
        encode_message("m1", room_id, "tab1 talking").into(),
    ))
    .await
    .unwrap();

    let msg1 = find_binary(&mut tab2, 5, |p| {
        matches!(p, server_frame::Payload::Message(_))
    })
    .await
    .expect("Tab2 receives Tab1 message after Tab2 left voice");
    if let server_frame::Payload::Message(m) = msg1 {
        assert_eq!(m.item.as_ref().unwrap().body, "tab1 talking");
    }

    tab2.send(awc::ws::Message::Binary(
        encode_message("m2", room_id, "tab2 replies").into(),
    ))
    .await
    .unwrap();

    let _ = find_binary(&mut tab1, 5, |p| {
        matches!(p, server_frame::Payload::Message(_))
    })
    .await;

    let msg2 = find_binary(&mut tab1, 5, |p| {
        matches!(p, server_frame::Payload::Message(_))
    })
    .await
    .expect("Tab1 receives Tab2 message");
    if let server_frame::Payload::Message(m) = msg2 {
        assert_eq!(m.item.as_ref().unwrap().body, "tab2 replies");
    }

    handle.stop(true).await;
}

#[actix_web::test]
async fn same_wallet_second_tab_voice_join_returns_already_joined() {
    ensure_voice_init();
    let ctx = setup_ctx();
    let room_slug = format!("voice-dup-tab-{}", random::<u64>());
    chat_db::create_room_if_not_exists(&ctx, &room_slug)
        .await
        .unwrap();

    let (addr, handle) = spawn_server!(ctx);
    let cookie = issue_paid_cookie_for_addr(addr, "alice_dup");

    let (_r1, mut tab1) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", cookie.clone())
        .connect()
        .await
        .unwrap();
    tab1.send(awc::ws::Message::Binary(
        encode_join("j1", &room_slug).into(),
    ))
    .await
    .unwrap();
    let room_id = match read_next_binary(&mut tab1).await {
        server_frame::Payload::Joined(j) => j.room_id,
        other => panic!("expected Joined frame, got {other:?}"),
    };
    let _ = read_next_binary(&mut tab1).await; // history

    let (_r2, mut tab2) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", cookie)
        .connect()
        .await
        .unwrap();
    tab2.send(awc::ws::Message::Binary(
        encode_join("j2", &room_slug).into(),
    ))
    .await
    .unwrap();
    let _ = read_next_binary(&mut tab2).await; // joined
    let _ = read_next_binary(&mut tab2).await; // history

    tab1.send(awc::ws::Message::Binary(
        encode_voice_join("vj-1", room_id).into(),
    ))
    .await
    .unwrap();
    let _ = find_binary(&mut tab1, 5, |p| {
        matches!(p, server_frame::Payload::VoiceState(_))
    })
    .await
    .expect("Tab1 joins voice");
    let _ = find_binary(&mut tab2, 5, |p| {
        matches!(p, server_frame::Payload::VoiceState(_))
    })
    .await
    .expect("Tab2 receives VoiceState from Tab1");

    tab2.send(awc::ws::Message::Binary(
        encode_voice_join("vj-2", room_id).into(),
    ))
    .await
    .unwrap();
    let err = find_binary(&mut tab2, 5, |p| {
        matches!(p, server_frame::Payload::VoiceError(_))
    })
    .await
    .expect("Tab2 receives VoiceError");
    match err {
        server_frame::Payload::VoiceError(e) => {
            assert_eq!(e.request_id, "vj-2");
            assert_eq!(e.code, "VOICE_ALREADY_JOINED");
            assert_eq!(e.room_id, room_id);
        }
        _ => unreachable!(),
    }

    tab1.send(awc::ws::Message::Binary(
        encode_voice_leave("vl-1", room_id).into(),
    ))
    .await
    .unwrap();
    let _ = find_binary(
        &mut tab2,
        5,
        |p| matches!(p, server_frame::Payload::VoiceState(s) if s.participants.is_empty()),
    )
    .await
    .expect("Tab2 sees Tab1 leave voice");

    tab2.send(awc::ws::Message::Binary(
        encode_voice_join("vj-3", room_id).into(),
    ))
    .await
    .unwrap();
    let joined_state = find_binary(
        &mut tab2,
        5,
        |p| matches!(p, server_frame::Payload::VoiceState(s) if s.participants.len() == 1),
    )
    .await
    .expect("Tab2 joins voice cleanly after Tab1 leaves");
    if let server_frame::Payload::VoiceState(s) = joined_state {
        assert_eq!(s.participants[0].sender_name, "alice_dup");
    }

    handle.stop(true).await;
}
