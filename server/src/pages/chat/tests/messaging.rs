use super::helpers::*;
use crate::generated::chat::server_frame;
use rand::random;

#[actix_web::test]
async fn join_sends_joined_and_history() {
    let ctx = setup_ctx();
    let room_slug = format!("room-{}", random::<u64>());
    let expected_room_id = chat_db::create_room_if_not_exists(&ctx, &room_slug)
        .await
        .unwrap();
    chat_db::insert_message(&ctx, &room_slug, "u1", "alice", "hello history")
        .await
        .unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    register_test_ctx(addr, ctx.clone());
    let sctx = ctx.clone();
    let server = HttpServer::new(move || {
        App::new()
            .app_data(sctx.clone())
            .service(chat_ws_page_handler)
    })
    .workers(2)
    .shutdown_timeout(0)
    .listen(listener)
    .unwrap()
    .run();
    let handle = server.handle();
    actix_web::rt::spawn(server);

    let cookie = issue_paid_cookie_for_addr(addr, "dima");
    let (_resp, mut ws) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", cookie)
        .connect()
        .await
        .unwrap();

    ws.send(awc::ws::Message::Binary(
        encode_join("r1", &room_slug).into(),
    ))
    .await
    .unwrap();

    let first = read_next_binary(&mut ws).await;
    let second = read_next_binary(&mut ws).await;
    let frames = vec![first, second];

    let joined = frames
        .iter()
        .find_map(|f| {
            if let server_frame::Payload::Joined(j) = f {
                Some(j)
            } else {
                None
            }
        })
        .expect("joined frame");
    assert_eq!(joined.room_slug, room_slug);
    assert_eq!(joined.room_id, expected_room_id);
    assert_eq!(joined.sender_name, "dima");

    let history = frames
        .iter()
        .find_map(|f| {
            if let server_frame::Payload::History(h) = f {
                Some(h)
            } else {
                None
            }
        })
        .expect("history frame");
    assert_eq!(history.room_id, expected_room_id);
    assert!(history.items.iter().any(|i| i.body == "hello history"));

    handle.stop(true).await;
}

#[actix_web::test]
async fn message_broadcasts_only_inside_room() {
    let ctx = setup_ctx();
    let room_slug = format!("room-{}", random::<u64>());
    let other_room = format!("room-{}", random::<u64>());
    let (addr, handle) = spawn_server!(ctx);

    let (mut ws1, room_id) = ws_join!(addr, room_slug, "alice");
    let (mut ws2, _) = ws_join!(addr, room_slug, "bob");
    let (mut ws_other, _) = ws_join!(addr, other_room, "charlie");

    ws1.send(awc::ws::Message::Binary(
        encode_message("m1", room_id, "hello room").into(),
    ))
    .await
    .unwrap();

    let msg1 = find_binary(&mut ws1, 5, |f| {
        matches!(f, server_frame::Payload::Message(_))
    })
    .await
    .expect("ws1 message");
    let msg2 = find_binary(&mut ws2, 5, |f| {
        matches!(f, server_frame::Payload::Message(_))
    })
    .await
    .expect("ws2 message");

    let item1 = match msg1 {
        server_frame::Payload::Message(m) => m.item.unwrap(),
        _ => unreachable!(),
    };
    let item2 = match msg2 {
        server_frame::Payload::Message(m) => m.item.unwrap(),
        _ => unreachable!(),
    };
    assert_eq!(item1.body, "hello room");
    assert_eq!(item1.room_id, room_id);
    assert_eq!(item2.body, "hello room");
    assert_eq!(item2.room_id, room_id);

    let no_msg = actix_web::rt::time::timeout(Duration::from_millis(300), ws_other.next()).await;
    assert!(no_msg.is_err(), "other room should not receive broadcast");

    handle.stop(true).await;
}

#[actix_web::test]
async fn oversized_payload_returns_bad_payload_and_connection_survives() {
    let ctx = setup_ctx();
    let room_slug = format!("room-{}", random::<u64>());
    let (addr, handle) = spawn_server!(ctx);

    let cookie = issue_paid_cookie_for_addr(addr, "dima");
    let (_resp, mut ws) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", cookie)
        .connect()
        .await
        .unwrap();

    let oversized = vec![0u8; WS_MAX_PAYLOAD_BYTES + 1];
    ws.send(awc::ws::Message::Binary(oversized.into()))
        .await
        .unwrap();

    let err = unwrap_error(read_next_binary(&mut ws).await);
    assert_eq!(err.code, "BAD_PAYLOAD");

    ws.send(awc::ws::Message::Binary(
        encode_join("j2", &room_slug).into(),
    ))
    .await
    .unwrap();
    let f1 = read_next_binary(&mut ws).await;
    let f2 = read_next_binary(&mut ws).await;
    assert!(
        matches!(f1, server_frame::Payload::Joined(_))
            || matches!(f2, server_frame::Payload::Joined(_)),
        "connection should remain alive after bad payload"
    );

    handle.stop(true).await;
}

#[actix_web::test]
async fn rate_limit_returns_rate_limited_error() {
    use crate::chat::service as chat_service;

    let ctx = setup_ctx();
    let room_slug = format!("room-{}", random::<u64>());
    let (addr, handle) = spawn_server!(ctx);
    let (mut ws, room_id) = ws_join!(addr, room_slug, "alice");

    for i in 0..(chat_service::RATE_LIMIT_MAX_MESSAGES + 1) {
        ws.send(awc::ws::Message::Binary(
            encode_message(&format!("m{i}"), room_id, &format!("hello-{i}")).into(),
        ))
        .await
        .unwrap();
    }

    let mut rate_limited = false;
    for _ in 0..(chat_service::RATE_LIMIT_MAX_MESSAGES + 2) {
        let f = read_next_binary(&mut ws).await;
        if let server_frame::Payload::Error(e) = f {
            if e.code == "RATE_LIMITED" {
                rate_limited = true;
                break;
            }
        }
    }
    assert!(rate_limited, "expected RATE_LIMITED error");

    handle.stop(true).await;
}

#[actix_web::test]
async fn malformed_payload_does_not_break_connection() {
    let ctx = setup_ctx();
    let room_slug = format!("room-{}", random::<u64>());
    let (addr, handle) = spawn_server!(ctx);

    let cookie = issue_paid_cookie_for_addr(addr, "alice");
    let (_resp, mut ws) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", cookie)
        .connect()
        .await
        .unwrap();

    ws.send(awc::ws::Message::Binary(vec![0xFF, 0xFF, 0xFF].into()))
        .await
        .unwrap();

    let err = unwrap_error(read_next_binary(&mut ws).await);
    assert_eq!(err.code, "BAD_PAYLOAD");

    ws.send(awc::ws::Message::Binary(
        encode_join("j2", &room_slug).into(),
    ))
    .await
    .unwrap();
    let f1 = read_next_binary(&mut ws).await;
    let f2 = read_next_binary(&mut ws).await;
    assert!(
        matches!(f1, server_frame::Payload::Joined(_))
            || matches!(f2, server_frame::Payload::Joined(_)),
        "socket should remain usable after malformed payload"
    );

    handle.stop(true).await;
}

#[actix_web::test]
async fn delete_broadcasts_deleted_event_to_room_clients() {
    let ctx = setup_ctx();
    let room_slug = format!("room-{}", random::<u64>());
    let (addr, handle) = spawn_server!(ctx);

    let (mut ws1, room_id) = ws_join!(addr, room_slug, "alice");
    let (mut ws2, _) = ws_join!(addr, room_slug, "bob");

    ws1.send(awc::ws::Message::Binary(
        encode_message("m1", room_id, "hello").into(),
    ))
    .await
    .unwrap();

    let msg1 = find_binary(&mut ws1, 5, |f| {
        matches!(f, server_frame::Payload::Message(_))
    })
    .await
    .expect("ws1 message");
    let _ = find_binary(&mut ws2, 5, |f| {
        matches!(f, server_frame::Payload::Message(_))
    })
    .await
    .expect("ws2 message");

    let message_id = match msg1 {
        server_frame::Payload::Message(m) => m.item.unwrap().id,
        _ => unreachable!(),
    };

    ws1.send(awc::ws::Message::Binary(
        encode_delete("d1", room_id, message_id).into(),
    ))
    .await
    .unwrap();

    let del1 = find_binary(&mut ws1, 5, |f| {
        matches!(f, server_frame::Payload::Deleted(_))
    })
    .await
    .expect("ws1 deleted");
    let del2 = find_binary(&mut ws2, 5, |f| {
        matches!(f, server_frame::Payload::Deleted(_))
    })
    .await
    .expect("ws2 deleted");

    let d1 = match del1 {
        server_frame::Payload::Deleted(d) => d,
        _ => unreachable!(),
    };
    let d2 = match del2 {
        server_frame::Payload::Deleted(d) => d,
        _ => unreachable!(),
    };
    assert_eq!(d1.message_id, message_id);
    assert_eq!(d1.room_id, room_id);
    assert_eq!(d2.message_id, message_id);
    assert_eq!(d2.room_id, room_id);

    handle.stop(true).await;
}

#[actix_web::test]
async fn reconnecting_with_same_session_cookie_preserves_wallet_sender_id_and_nickname() {
    let ctx = setup_ctx();
    let room_slug = format!("room-{}", random::<u64>());
    let (addr, handle) = spawn_server!(ctx.clone());

    let wallet_a = wallet_for_label("wallet_alice");
    let cookie_a =
        issue_test_session_cookie_with_nickname(&ctx, &wallet_a, true, Some("alice_eth"));

    let (_resp1, mut ws1) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", cookie_a.clone())
        .connect()
        .await
        .unwrap();
    ws1.send(awc::ws::Message::Binary(
        encode_join("j1", &room_slug).into(),
    ))
    .await
    .unwrap();

    let joined1 = match read_next_binary(&mut ws1).await {
        server_frame::Payload::Joined(j) => j,
        other => panic!("expected Joined frame, got {other:?}"),
    };
    assert_eq!(joined1.sender_id, wallet_a);
    assert_eq!(joined1.sender_name, "alice_eth");
    assert_eq!(joined1.room_slug, room_slug);
    assert!(joined1.room_id > 0);
    let _ = read_next_binary(&mut ws1).await; // history
    drop(ws1);

    let (_resp2, mut ws2) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", cookie_a)
        .connect()
        .await
        .unwrap();
    ws2.send(awc::ws::Message::Binary(
        encode_join("j2", &room_slug).into(),
    ))
    .await
    .unwrap();

    let joined2 = match read_next_binary(&mut ws2).await {
        server_frame::Payload::Joined(j) => j,
        other => panic!("expected Joined frame on reconnect, got {other:?}"),
    };
    assert_eq!(joined2.sender_id, wallet_a);
    assert_eq!(joined2.sender_name, "alice_eth");
    assert_eq!(joined2.room_slug, room_slug);
    assert_eq!(joined2.room_id, joined1.room_id);

    handle.stop(true).await;
}

#[actix_web::test]
async fn ws_upgrade_rejects_missing_invalid_expired_and_revoked_sessions() {
    let ctx = setup_ctx();
    let (addr, handle) = spawn_server!(ctx.clone());

    let no_cookie_err = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .connect()
        .await
        .err()
        .expect("missing session cookie must fail upgrade");
    assert!(matches!(
        no_cookie_err,
        awc::error::WsClientError::InvalidResponseStatus(actix_web::http::StatusCode::UNAUTHORIZED)
    ));

    let unknown_cookie_err = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", "month_session=unknown_token_123")
        .connect()
        .await
        .err()
        .expect("unknown session token must fail upgrade");
    assert!(matches!(
        unknown_cookie_err,
        awc::error::WsClientError::InvalidResponseStatus(actix_web::http::StatusCode::UNAUTHORIZED)
    ));

    let paid_wallet = wallet_for_label("paid_expired_session");
    let _ = issue_test_session_cookie(&ctx, &paid_wallet, true);
    let expired_token = {
        let conn = ctx.pool.get().unwrap();
        let past_now = chrono::Utc::now().timestamp() - 3600;
        let session = crate::auth::db::create_session(&conn, &paid_wallet, past_now, 60).unwrap();
        session.token
    };
    let expired_cookie_err = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", format!("month_session={expired_token}"))
        .connect()
        .await
        .err()
        .expect("expired session token must fail upgrade");
    assert!(matches!(
        expired_cookie_err,
        awc::error::WsClientError::InvalidResponseStatus(actix_web::http::StatusCode::UNAUTHORIZED)
    ));

    let revoked_wallet = wallet_for_label("paid_revoked_session");
    let revoked_cookie = issue_test_session_cookie(&ctx, &revoked_wallet, true);
    let revoked_token = revoked_cookie
        .strip_prefix("month_session=")
        .unwrap()
        .to_string();
    {
        let conn = ctx.pool.get().unwrap();
        assert!(crate::auth::db::revoke_session(&conn, &revoked_token).unwrap());
    }
    let revoked_cookie_err = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", revoked_cookie)
        .connect()
        .await
        .err()
        .expect("revoked session token must fail upgrade");
    assert!(matches!(
        revoked_cookie_err,
        awc::error::WsClientError::InvalidResponseStatus(actix_web::http::StatusCode::UNAUTHORIZED)
    ));

    handle.stop(true).await;
}

#[actix_web::test]
async fn unpaid_wallet_is_rejected_on_upgrade_and_join_with_payment_required() {
    let ctx = setup_ctx();
    let room_slug = format!("room-{}", random::<u64>());
    let (addr, handle) = spawn_server!(ctx.clone());

    let unpaid_wallet = wallet_for_label("unpaid_user");
    let unpaid_cookie = issue_test_session_cookie(&ctx, &unpaid_wallet, false);

    let upgrade_err = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", unpaid_cookie)
        .connect()
        .await
        .err()
        .expect("unpaid wallet must be rejected at WS upgrade");
    assert!(matches!(
        upgrade_err,
        awc::error::WsClientError::InvalidResponseStatus(actix_web::http::StatusCode::FORBIDDEN)
    ));

    let expired_access_wallet = wallet_for_label("expired_access_user");
    let expired_access_cookie = issue_test_session_cookie(&ctx, &expired_access_wallet, true);
    {
        let conn = ctx.pool.get().unwrap();
        let expired_paid_at =
            chrono::Utc::now().timestamp() - crate::auth::DEFAULT_ACCESS_DURATION_SECS - 10;
        conn.execute(
            format!(
                "UPDATE {} SET claimed_at = ?1 WHERE wallet_address = ?2",
                crate::auth::db::CLAIMED_PAYMENTS_TABLE
            )
            .as_str(),
            (expired_paid_at, &expired_access_wallet),
        )
        .unwrap();
    }
    let expired_access_err = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", expired_access_cookie)
        .connect()
        .await
        .err()
        .expect("expired paid access wallet must be rejected at WS upgrade");
    assert!(matches!(
        expired_access_err,
        awc::error::WsClientError::InvalidResponseStatus(actix_web::http::StatusCode::FORBIDDEN)
    ));

    let expiring_wallet = wallet_for_label("expiring_before_join_user");
    let expiring_cookie =
        issue_test_session_cookie_with_nickname(&ctx, &expiring_wallet, true, Some("expiring"));
    let (_resp, mut ws) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", expiring_cookie)
        .connect()
        .await
        .unwrap();

    {
        let conn = ctx.pool.get().unwrap();
        let expired_paid_at =
            chrono::Utc::now().timestamp() - crate::auth::DEFAULT_ACCESS_DURATION_SECS - 10;
        conn.execute(
            format!(
                "UPDATE {} SET claimed_at = ?1 WHERE wallet_address = ?2",
                crate::auth::db::CLAIMED_PAYMENTS_TABLE
            )
            .as_str(),
            (expired_paid_at, &expiring_wallet),
        )
        .unwrap();
    }

    ws.send(awc::ws::Message::Binary(
        encode_join("j-unpaid", &room_slug).into(),
    ))
    .await
    .unwrap();

    let err = unwrap_error(read_next_binary(&mut ws).await);
    assert_eq!(err.code, "PAYMENT_REQUIRED");

    handle.stop(true).await;
}

#[actix_web::test]
async fn wallet_without_profile_nickname_cannot_join_room() {
    let ctx = setup_ctx();
    let room_slug = format!("room-{}", random::<u64>());
    let (addr, handle) = spawn_server!(ctx.clone());

    let wallet_bob = wallet_for_label("no_nick_bob_wallet");
    let cookie_bob = issue_test_session_cookie(&ctx, &wallet_bob, true);
    let (_resp, mut ws_bob) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", cookie_bob)
        .connect()
        .await
        .unwrap();

    ws_bob
        .send(awc::ws::Message::Binary(
            encode_join("j-no-nick", &room_slug).into(),
        ))
        .await
        .unwrap();

    let err = unwrap_error(read_next_binary(&mut ws_bob).await);
    assert_eq!(err.code, "VALIDATION_ERROR");

    handle.stop(true).await;
}

#[actix_web::test]
async fn wallet_a_cannot_delete_wallet_b_message() {
    let ctx = setup_ctx();
    let room_slug = format!("room-{}", random::<u64>());
    let (addr, handle) = spawn_server!(ctx);

    let (mut ws_a, room_id) = ws_join!(addr, room_slug, "alice");
    let (mut ws_b, _) = ws_join!(addr, room_slug, "bob");

    ws_b.send(awc::ws::Message::Binary(
        encode_message("m-b", room_id, "bob message").into(),
    ))
    .await
    .unwrap();

    let msg_a = find_binary(&mut ws_a, 5, |f| {
        matches!(f, server_frame::Payload::Message(_))
    })
    .await
    .expect("ws_a receives bob's message");
    let _ = find_binary(&mut ws_b, 5, |f| {
        matches!(f, server_frame::Payload::Message(_))
    })
    .await
    .expect("ws_b receives own message");

    let bob_message_id = match msg_a {
        server_frame::Payload::Message(m) => m.item.unwrap().id,
        _ => unreachable!(),
    };

    ws_a.send(awc::ws::Message::Binary(
        encode_delete("del-unauth", room_id, bob_message_id).into(),
    ))
    .await
    .unwrap();

    let err = unwrap_error(read_next_binary(&mut ws_a).await);
    assert_eq!(err.code, "VALIDATION_ERROR");

    handle.stop(true).await;
}

#[actix_web::test]
async fn unjoined_and_failed_join_connections_do_not_receive_room_broadcasts() {
    let ctx = setup_ctx();
    let room_slug = format!("room-{}", random::<u64>());
    let (addr, handle) = spawn_server!(ctx.clone());

    let (mut ws_alice, room_id) = ws_join!(addr, room_slug, "alice");

    let wallet_bob = wallet_for_label("unjoined_bob");
    let cookie_bob =
        issue_test_session_cookie_with_nickname(&ctx, &wallet_bob, true, Some("unjoined_bob"));
    let (_resp_b, mut ws_bob_unjoined) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", cookie_bob)
        .connect()
        .await
        .unwrap();

    let wallet_charlie = wallet_for_label("failed_join_charlie");
    let cookie_charlie =
        issue_test_session_cookie_with_nickname(&ctx, &wallet_charlie, true, Some("charlie"));
    let (_resp_c, mut ws_charlie) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", cookie_charlie)
        .connect()
        .await
        .unwrap();
    ws_charlie
        .send(awc::ws::Message::Binary(
            encode_join("j-charlie-bad", "bad/room").into(),
        ))
        .await
        .unwrap();
    let join_err = unwrap_error(read_next_binary(&mut ws_charlie).await);
    assert_eq!(join_err.code, "VALIDATION_ERROR");

    ws_alice
        .send(awc::ws::Message::Binary(
            encode_message("m-secret", room_id, "secret paid message").into(),
        ))
        .await
        .unwrap();

    let alice_msg = find_binary(&mut ws_alice, 5, |f| {
        matches!(f, server_frame::Payload::Message(_))
    })
    .await
    .expect("Alice receives her own broadcast");
    let msg_id = match alice_msg {
        server_frame::Payload::Message(m) => m.item.unwrap().id,
        _ => unreachable!(),
    };

    let att_bytes = b"confidential attachment";
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_upload_start(
                "up-sec",
                room_id,
                msg_id,
                "secret.txt",
                att_bytes.len() as u32,
                "text/plain",
            )
            .into(),
        ))
        .await
        .unwrap();
    let ready = find_binary(&mut ws_alice, 5, |f| {
        matches!(f, server_frame::Payload::UploadReady(_))
    })
    .await
    .expect("upload_ready");
    let upload_id = match ready {
        server_frame::Payload::UploadReady(r) => r.upload_id,
        _ => unreachable!(),
    };
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_upload_chunk_frame(upload_id, 0, att_bytes).into(),
        ))
        .await
        .unwrap();
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_upload_end("up-sec", upload_id).into(),
        ))
        .await
        .unwrap();
    let _ = find_binary(&mut ws_alice, 5, |f| {
        matches!(f, server_frame::Payload::UploadDone(_))
    })
    .await
    .expect("Alice receives upload_done broadcast");

    ws_alice
        .send(awc::ws::Message::Binary(
            encode_delete("del-sec", room_id, msg_id).into(),
        ))
        .await
        .unwrap();
    let _ = find_binary(&mut ws_alice, 5, |f| {
        matches!(f, server_frame::Payload::Deleted(_))
    })
    .await
    .expect("Alice receives deleted broadcast");

    let bob_recv =
        actix_web::rt::time::timeout(Duration::from_millis(300), ws_bob_unjoined.next()).await;
    assert!(
        bob_recv.is_err(),
        "unjoined connection must not receive room broadcasts"
    );

    let charlie_recv =
        actix_web::rt::time::timeout(Duration::from_millis(300), ws_charlie.next()).await;
    assert!(
        charlie_recv.is_err(),
        "connection with failed Join must not receive room broadcasts"
    );

    ws_charlie
        .send(awc::ws::Message::Binary(
            encode_join("j-charlie-ok", &room_slug).into(),
        ))
        .await
        .unwrap();
    let _ = read_next_binary(&mut ws_charlie).await; // joined
    let _ = read_next_binary(&mut ws_charlie).await; // history

    ws_alice
        .send(awc::ws::Message::Binary(
            encode_message("m-after-join", room_id, "welcome charlie").into(),
        ))
        .await
        .unwrap();
    let charlie_msg = find_binary(&mut ws_charlie, 5, |f| {
        matches!(f, server_frame::Payload::Message(_))
    })
    .await
    .expect("Charlie receives broadcast after successful Join");
    match charlie_msg {
        server_frame::Payload::Message(m) => {
            assert_eq!(m.item.unwrap().body, "welcome charlie");
        }
        _ => unreachable!(),
    }

    handle.stop(true).await;
}

#[actix_web::test]
async fn roomless_ws_supports_ping_and_rejects_unjoined_room_actions_with_not_in_room() {
    let ctx = setup_ctx();
    let (addr, handle) = spawn_server!(ctx);

    let cookie = issue_paid_cookie_for_addr(addr, "alice");
    let (_resp, mut ws) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", cookie)
        .connect()
        .await
        .unwrap();

    ws.send(awc::ws::Message::Binary(encode_ping("p1").into()))
        .await
        .unwrap();

    ws.send(awc::ws::Message::Binary(
        encode_message("m1", 42, "hello").into(),
    ))
    .await
    .unwrap();
    assert_eq!(
        unwrap_error(read_next_binary(&mut ws).await).code,
        "NOT_IN_ROOM"
    );

    ws.send(awc::ws::Message::Binary(encode_delete("d1", 42, 1).into()))
        .await
        .unwrap();
    assert_eq!(
        unwrap_error(read_next_binary(&mut ws).await).code,
        "NOT_IN_ROOM"
    );

    ws.send(awc::ws::Message::Binary(encode_voice_join("v1", 42).into()))
        .await
        .unwrap();
    match read_next_binary(&mut ws).await {
        server_frame::Payload::VoiceError(err) => {
            assert_eq!(err.code, "NOT_IN_ROOM");
            assert_eq!(err.room_id, 42);
        }
        other => panic!("expected VoiceError NOT_IN_ROOM, got {other:?}"),
    }

    handle.stop(true).await;
}

#[actix_web::test]
async fn single_ws_joins_multiple_rooms_and_leaves_one_independently() {
    let ctx = setup_ctx();
    let room_a = format!("room-a-{}", random::<u64>());
    let room_b = format!("room-b-{}", random::<u64>());
    let (addr, handle) = spawn_server!(ctx);

    let (mut ws_alice, room_a_id) = ws_join!(addr, room_a, "alice");
    ws_alice
        .send(awc::ws::Message::Binary(encode_join("j-b", &room_b).into()))
        .await
        .unwrap();
    let room_b_id = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::Joined(j) => {
            assert_eq!(j.room_slug, room_b);
            assert_ne!(j.room_id, room_a_id);
            j.room_id
        }
        other => panic!("expected Joined for room_b, got {other:?}"),
    };
    match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::History(h) => assert_eq!(h.room_id, room_b_id),
        other => panic!("expected History for room_b, got {other:?}"),
    }

    let (mut ws_bob, _) = ws_join!(addr, room_a, "bob");
    let (mut ws_charlie, _) = ws_join!(addr, room_b, "charlie");

    ws_alice
        .send(awc::ws::Message::Binary(
            encode_message("m-a", room_a_id, "hi bob").into(),
        ))
        .await
        .unwrap();
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_message("m-b", room_b_id, "hi charlie").into(),
        ))
        .await
        .unwrap();

    let bob_msg = find_binary(&mut ws_bob, 5, |f| {
        matches!(f, server_frame::Payload::Message(_))
    })
    .await
    .expect("Bob receives room_a message");
    match bob_msg {
        server_frame::Payload::Message(m) => {
            let item = m.item.unwrap();
            assert_eq!(item.room_id, room_a_id);
            assert_eq!(item.body, "hi bob");
        }
        _ => unreachable!(),
    }

    let charlie_msg = find_binary(&mut ws_charlie, 5, |f| {
        matches!(f, server_frame::Payload::Message(_))
    })
    .await
    .expect("Charlie receives room_b message");
    match charlie_msg {
        server_frame::Payload::Message(m) => {
            let item = m.item.unwrap();
            assert_eq!(item.room_id, room_b_id);
            assert_eq!(item.body, "hi charlie");
        }
        _ => unreachable!(),
    }

    let _ = read_next_binary(&mut ws_alice).await;
    let _ = read_next_binary(&mut ws_alice).await;

    ws_alice
        .send(awc::ws::Message::Binary(
            encode_leave_room("l-a", room_a_id).into(),
        ))
        .await
        .unwrap();
    match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::LeftRoom(left) => {
            assert_eq!(left.request_id, "l-a");
            assert_eq!(left.room_id, room_a_id);
        }
        other => panic!("expected LeftRoom, got {other:?}"),
    }

    ws_bob
        .send(awc::ws::Message::Binary(
            encode_message("m-a2", room_a_id, "after leave").into(),
        ))
        .await
        .unwrap();
    let no_msg = actix_web::rt::time::timeout(Duration::from_millis(250), ws_alice.next()).await;
    assert!(
        no_msg.is_err(),
        "Alice should not receive room_a after LeaveRoom"
    );

    ws_charlie
        .send(awc::ws::Message::Binary(
            encode_message("m-b2", room_b_id, "still here").into(),
        ))
        .await
        .unwrap();
    let alice_b_msg = find_binary(&mut ws_alice, 5, |f| {
        matches!(f, server_frame::Payload::Message(_))
    })
    .await
    .expect("Alice still receives room_b broadcasts");
    match alice_b_msg {
        server_frame::Payload::Message(m) => {
            let item = m.item.unwrap();
            assert_eq!(item.room_id, room_b_id);
            assert_eq!(item.body, "still here");
        }
        _ => unreachable!(),
    }

    handle.stop(true).await;
}

#[actix_web::test]
async fn per_user_connection_limit_rejects_excess_tabs_without_blocking_other_users() {
    use crate::chat::service::MAX_CONNECTIONS_PER_USER;

    let ctx = setup_ctx();
    let (addr, handle) = spawn_server!(ctx);
    let alice_cookie = issue_paid_cookie_for_addr(addr, "alice_tabs");
    let bob_cookie = issue_paid_cookie_for_addr(addr, "bob_tabs");

    let mut alice_tabs = Vec::new();
    for _ in 0..MAX_CONNECTIONS_PER_USER {
        let (_resp, ws) = awc::Client::new()
            .ws(format!("ws://{}/ws/chat", addr))
            .set_header("Origin", "http://localhost:8080")
            .set_header("Cookie", alice_cookie.clone())
            .connect()
            .await
            .unwrap();
        alice_tabs.push(ws);
    }

    let (_resp, mut extra_ws) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", alice_cookie)
        .connect()
        .await
        .unwrap();
    let err = unwrap_error(read_next_binary(&mut extra_ws).await);
    assert_eq!(err.code, "CONNECTION_LIMIT_EXCEEDED");

    let (_resp, mut bob_ws) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", bob_cookie)
        .connect()
        .await
        .unwrap();
    bob_ws
        .send(awc::ws::Message::Binary(encode_ping("bob-ok").into()))
        .await
        .unwrap();
    let no_err = actix_web::rt::time::timeout(Duration::from_millis(200), bob_ws.next()).await;
    assert!(no_err.is_err(), "Bob should not receive an error");

    drop(alice_tabs);
    handle.stop(true).await;
}

#[actix_web::test]
async fn session_revocation_and_access_expiry_revoke_broadcasts_and_close_socket() {
    let ctx = setup_ctx();
    let room_slug = format!("room-{}", random::<u64>());
    let (addr, handle) = spawn_server!(ctx.clone());

    let (mut ws_alice, room_id) = ws_join!(addr, room_slug, "alice");
    let (mut ws_bob, _) = ws_join!(addr, room_slug, "bob");
    let (mut ws_charlie, _) = ws_join!(addr, room_slug, "charlie");

    ws_alice
        .send(awc::ws::Message::Binary(encode_ping("p-ok").into()))
        .await
        .unwrap();

    let wallet_bob = wallet_for_addr(addr, "bob");
    {
        let conn = ctx.pool.get().unwrap();
        conn.execute(
            format!(
                "DELETE FROM {} WHERE wallet_address = ?1",
                crate::auth::db::AUTH_SESSIONS_TABLE
            )
            .as_str(),
            (&wallet_bob,),
        )
        .unwrap();
    }

    let wallet_charlie = wallet_for_addr(addr, "charlie");
    {
        let conn = ctx.pool.get().unwrap();
        let expired_paid_at =
            chrono::Utc::now().timestamp() - crate::auth::DEFAULT_ACCESS_DURATION_SECS - 5;
        conn.execute(
            format!(
                "UPDATE {} SET claimed_at = ?1 WHERE wallet_address = ?2",
                crate::auth::db::CLAIMED_PAYMENTS_TABLE
            )
            .as_str(),
            (expired_paid_at, &wallet_charlie),
        )
        .unwrap();
    }

    ws_alice
        .send(awc::ws::Message::Binary(
            encode_message("m-live", room_id, "only active members see this").into(),
        ))
        .await
        .unwrap();

    let alice_msg = find_binary(&mut ws_alice, 5, |f| {
        matches!(f, server_frame::Payload::Message(_))
    })
    .await
    .expect("Alice receives her broadcast");
    match alice_msg {
        server_frame::Payload::Message(m) => {
            assert_eq!(m.item.unwrap().body, "only active members see this");
        }
        _ => unreachable!(),
    }

    let bob_err = unwrap_error(read_next_binary(&mut ws_bob).await);
    assert_eq!(bob_err.code, "UNAUTHORIZED");
    let bob_next = actix_web::rt::time::timeout(Duration::from_secs(1), ws_bob.next())
        .await
        .expect("bob close frame should arrive");
    assert!(matches!(
        bob_next,
        Some(Ok(awc::ws::Frame::Close(_))) | None
    ));

    let charlie_err = unwrap_error(read_next_binary(&mut ws_charlie).await);
    assert_eq!(charlie_err.code, "PAYMENT_REQUIRED");
    let charlie_next = actix_web::rt::time::timeout(Duration::from_secs(1), ws_charlie.next())
        .await
        .expect("charlie close frame should arrive");
    assert!(matches!(
        charlie_next,
        Some(Ok(awc::ws::Frame::Close(_))) | None
    ));

    handle.stop(true).await;
}

#[actix_web::test]
async fn private_room_ws_acl_allows_members_and_rejects_non_members_with_forbidden() {
    let ctx = setup_ctx();
    let (addr, handle) = spawn_server!(ctx.clone());

    let wallet_alice = wallet_for_addr(addr, "alice");
    let wallet_bob = wallet_for_addr(addr, "bob");
    let wallet_charlie = wallet_for_addr(addr, "charlie");

    let cookie_alice =
        issue_test_session_cookie_with_nickname(&ctx, &wallet_alice, true, Some("alice"));
    let cookie_bob = issue_test_session_cookie_with_nickname(&ctx, &wallet_bob, true, Some("bob"));
    let cookie_charlie =
        issue_test_session_cookie_with_nickname(&ctx, &wallet_charlie, true, Some("charlie"));

    let private_room = {
        let mut conn = ctx.pool.get().unwrap();
        chat_db::get_or_create_private_pair_room(&mut conn, &wallet_alice, &wallet_bob).unwrap()
    };

    // Alice joins the private room cleanly
    let (_r_a, mut ws_alice) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", cookie_alice)
        .connect()
        .await
        .unwrap();
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_join("j-alice", &private_room.slug).into(),
        ))
        .await
        .unwrap();
    let joined_a = match read_next_binary(&mut ws_alice).await {
        server_frame::Payload::Joined(j) => j,
        other => panic!("expected Joined for Alice, got {other:?}"),
    };
    assert_eq!(joined_a.room_id, private_room.id);
    assert_eq!(joined_a.room_slug, private_room.slug);
    let _ = read_next_binary(&mut ws_alice).await; // history

    // Bob joins the private room cleanly
    let (_r_b, mut ws_bob) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", cookie_bob)
        .connect()
        .await
        .unwrap();
    ws_bob
        .send(awc::ws::Message::Binary(
            encode_join("j-bob", &private_room.slug).into(),
        ))
        .await
        .unwrap();
    let joined_b = match read_next_binary(&mut ws_bob).await {
        server_frame::Payload::Joined(j) => j,
        other => panic!("expected Joined for Bob, got {other:?}"),
    };
    assert_eq!(joined_b.room_id, private_room.id);
    let _ = read_next_binary(&mut ws_bob).await; // history

    // Charlie (paid, authenticated non-member) attempts ClientJoin → FORBIDDEN
    let (_r_c, mut ws_charlie) = awc::Client::new()
        .ws(format!("ws://{}/ws/chat", addr))
        .set_header("Origin", "http://localhost:8080")
        .set_header("Cookie", cookie_charlie)
        .connect()
        .await
        .unwrap();
    ws_charlie
        .send(awc::ws::Message::Binary(
            encode_join("j-charlie", &private_room.slug).into(),
        ))
        .await
        .unwrap();
    let err_c = unwrap_error(read_next_binary(&mut ws_charlie).await);
    assert_eq!(err_c.code, "FORBIDDEN");
    assert_eq!(err_c.request_id, "j-charlie");

    // Alice sends a private message; Bob receives it, Charlie does NOT
    ws_alice
        .send(awc::ws::Message::Binary(
            encode_message("m-priv", private_room.id, "just between us").into(),
        ))
        .await
        .unwrap();

    let bob_msg = find_binary(&mut ws_bob, 5, |f| {
        matches!(f, server_frame::Payload::Message(_))
    })
    .await
    .expect("Bob should receive private message");
    match bob_msg {
        server_frame::Payload::Message(m) => {
            assert_eq!(m.item.unwrap().body, "just between us");
        }
        _ => unreachable!(),
    }

    let charlie_recv =
        actix_web::rt::time::timeout(Duration::from_millis(250), ws_charlie.next()).await;
    assert!(
        charlie_recv.is_err(),
        "non-member Charlie must not receive private room broadcasts"
    );

    handle.stop(true).await;
}
