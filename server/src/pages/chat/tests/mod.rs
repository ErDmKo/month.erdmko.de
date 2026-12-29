mod attachments;
mod calls;
mod helpers;
mod messaging;
mod voice;

use super::{
    chat_landing_page_handler, chat_private_room_page_handler, chat_room_page_handler,
    is_public_chat_room, legacy_chat_landing_redirect_handler,
    legacy_chat_private_room_redirect_handler, legacy_chat_room_redirect_handler,
    sanitize_room_slug,
};
use crate::auth::SESSION_COOKIE_NAME;
use crate::auth::db::{create_session, record_payment};
use crate::auth::payment::PaymentConfig;
use crate::pages::{
    apex_host_guard, base64_page_handler, chat_host_guard, main_page_handler, month_page_handler,
    random_page_handler, robots_txt_handler, sitemap_xml_handler, slugify_page_handler,
    tennis_page_handler, tetris_page_handler,
};
use actix_web::{
    App,
    http::{StatusCode, header},
    middleware, test, web,
};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use tera::Tera;

fn load_test_templates_and_css() -> (Arc<RwLock<Tera>>, serde_json::Value) {
    let candidates = [
        (
            "server/templates/*",
            "assets/css/minified/style.module.json",
        ),
        ("templates/*", "../assets/css/minified/style.module.json"),
    ];
    for (tpl_glob, css_rel) in candidates {
        if let Ok(css_raw) = fs::read_to_string(css_rel) {
            let tera = Tera::new(tpl_glob).expect("Tera templates should parse cleanly");
            let css = serde_json::from_str(&css_raw).expect("CSS map should parse");
            return (Arc::new(RwLock::new(tera)), css);
        }
    }
    panic!("Failed to locate templates and style.module.json for test");
}

#[actix_web::test]
async fn room_slug_sanitization_and_public_room_classification() {
    assert_eq!(sanitize_room_slug("  rust devs 2026! "), "rust-devs-2026");
    assert_eq!(sanitize_room_slug("my_room-1"), "my_room-1");
    assert_eq!(sanitize_room_slug("   ---   "), "");
    assert!(is_public_chat_room("general"));
    assert!(is_public_chat_room("rust"));
    assert!(!is_public_chat_room("secret-room-42"));
}

#[actix_web::test]
async fn sitemap_xml_and_robots_txt_are_host_scoped_and_every_entry_resolves_200() {
    let (templates, css) = load_test_templates_and_css();
    let base_ctx = helpers::setup_ctx();
    let app_ctx = web::Data::new(crate::app::AppCtx {
        static_path: PathBuf::new(),
        pool: base_ctx.pool.clone(),
        css,
    });

    let app = test::init_service(
        App::new()
            .wrap(middleware::NormalizePath::trim())
            .app_data(app_ctx)
            .app_data(templates)
            .service(robots_txt_handler)
            .service(sitemap_xml_handler)
            .service(
                web::scope("")
                    .guard(chat_host_guard())
                    .service(chat_landing_page_handler)
                    .service(chat_private_room_page_handler)
                    .service(chat_room_page_handler),
            )
            .service(
                web::scope("")
                    .guard(apex_host_guard())
                    .service(main_page_handler)
                    .service(legacy_chat_landing_redirect_handler)
                    .service(legacy_chat_private_room_redirect_handler)
                    .service(legacy_chat_room_redirect_handler)
                    .service(base64_page_handler)
                    .service(random_page_handler)
                    .service(month_page_handler)
                    .service(slugify_page_handler)
                    .service(tetris_page_handler)
                    .service(tennis_page_handler),
            ),
    )
    .await;

    // 1. Apex sitemap omits /chat and every entry resolves 200 OK on erdmko.dev
    let apex_sitemap_resp = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/sitemap.xml")
            .insert_header((header::HOST, "erdmko.dev"))
            .to_request(),
    )
    .await;
    assert_eq!(apex_sitemap_resp.status(), StatusCode::OK);
    let apex_xml_bytes = test::read_body(apex_sitemap_resp).await;
    let apex_xml = std::str::from_utf8(&apex_xml_bytes).expect("utf-8 xml");
    assert!(!apex_xml.contains("/chat"));
    assert!(!apex_xml.contains("/public/"));

    let mut apex_loc_count = 0usize;
    for chunk in apex_xml.split("<loc>").skip(1) {
        let loc = chunk.split("</loc>").next().expect("closing </loc>");
        let path = loc
            .strip_prefix("https://erdmko.dev")
            .expect("apex sitemap URL should start with apex origin");
        let page_resp = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(path)
                .insert_header((header::HOST, "erdmko.dev"))
                .to_request(),
        )
        .await;
        assert_eq!(
            page_resp.status(),
            StatusCode::OK,
            "apex sitemap path {path} must resolve anonymously to 200 OK"
        );
        apex_loc_count += 1;
    }
    assert!(apex_loc_count >= 7);

    // 2. Chat subdomain sitemap lists only https://chat.erdmko.dev/ and resolves 200 OK
    let chat_sitemap_resp = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/sitemap.xml")
            .insert_header((header::HOST, "chat.erdmko.dev"))
            .to_request(),
    )
    .await;
    assert_eq!(chat_sitemap_resp.status(), StatusCode::OK);
    let chat_xml_bytes = test::read_body(chat_sitemap_resp).await;
    let chat_xml = std::str::from_utf8(&chat_xml_bytes).expect("utf-8 xml");
    assert!(chat_xml.contains("<loc>https://chat.erdmko.dev/</loc>"));
    assert!(!chat_xml.contains("/public/general"));
    assert!(!chat_xml.contains("/private/"));

    let chat_home_resp = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/")
            .insert_header((header::HOST, "chat.erdmko.dev"))
            .to_request(),
    )
    .await;
    assert_eq!(chat_home_resp.status(), StatusCode::OK);

    // 3. robots.txt is host-specific
    let apex_robots = test::read_body(
        test::call_service(
            &app,
            test::TestRequest::get()
                .uri("/robots.txt")
                .insert_header((header::HOST, "erdmko.dev"))
                .to_request(),
        )
        .await,
    )
    .await;
    assert!(
        std::str::from_utf8(&apex_robots)
            .unwrap()
            .contains("Sitemap: https://erdmko.dev/sitemap.xml")
    );

    let chat_robots = test::read_body(
        test::call_service(
            &app,
            test::TestRequest::get()
                .uri("/robots.txt")
                .insert_header((header::HOST, "chat.erdmko.dev"))
                .to_request(),
        )
        .await,
    )
    .await;
    let chat_robots_str = std::str::from_utf8(&chat_robots).unwrap();
    assert!(chat_robots_str.contains("Sitemap: https://chat.erdmko.dev/sitemap.xml"));
    assert!(chat_robots_str.contains("Disallow: /public/"));
    assert!(chat_robots_str.contains("Disallow: /private/"));

    // 4. Homepage routes are isolated from chat.erdmko.dev (404)
    for isolated_path in ["/tetris", "/month", "/base64"] {
        let resp = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(isolated_path)
                .insert_header((header::HOST, "chat.erdmko.dev"))
                .to_request(),
        )
        .await;
        assert_eq!(
            resp.status(),
            StatusCode::NOT_FOUND,
            "{isolated_path} must return 404 on chat.erdmko.dev"
        );
    }

    // 5. Legacy /chat* routes on erdmko.dev return 301 permanent redirects to chat.erdmko.dev
    for (legacy_uri, expected_location) in [
        ("/chat", "https://chat.erdmko.dev/"),
        (
            "/chat?room=general",
            "https://chat.erdmko.dev/?room=general",
        ),
        ("/chat/general", "https://chat.erdmko.dev/public/general"),
        (
            "/chat/private/deadbeef?autovoice=1",
            "https://chat.erdmko.dev/private/deadbeef?autovoice=1",
        ),
    ] {
        let resp = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(legacy_uri)
                .insert_header((header::HOST, "erdmko.dev"))
                .to_request(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::MOVED_PERMANENTLY);
        assert_eq!(
            resp.headers().get(header::LOCATION).unwrap(),
            expected_location
        );
    }

    // 6. Local dev apex host (localhost:8080) redirects /chat/general -> http://chat.localhost:8080/public/general
    let local_redir = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/chat/general")
            .insert_header((header::HOST, "localhost:8080"))
            .to_request(),
    )
    .await;
    assert_eq!(local_redir.status(), StatusCode::MOVED_PERMANENTLY);
    assert_eq!(
        local_redir.headers().get(header::LOCATION).unwrap(),
        "http://chat.localhost:8080/public/general"
    );
}

#[actix_web::test]
async fn chat_landing_and_room_copy_metadata_and_json_ld_match_paid_wallet_access() {
    let (templates, css) = load_test_templates_and_css();
    let base_ctx = helpers::setup_ctx();
    let app_ctx = web::Data::new(crate::app::AppCtx {
        static_path: PathBuf::new(),
        pool: base_ctx.pool.clone(),
        css,
    });
    let custom_cfg = PaymentConfig {
        chain_id: 11_155_111,
        rpc_url: "https://ethereum-sepolia-rpc.publicnode.com".to_string(),
        recipient_address: "0x2222222222222222222222222222222222222222".to_string(),
        min_payment_wei: 2_000_000_000_000_000, // 0.002 ETH
        access_duration_secs: 7 * 86_400,       // 7 days
    };

    let app = test::init_service(
        App::new()
            .app_data(app_ctx.clone())
            .app_data(web::Data::new(custom_cfg))
            .app_data(templates)
            .service(chat_landing_page_handler)
            .service(chat_room_page_handler),
    )
    .await;

    // 1. Anonymous GET / on chat.erdmko.dev renders configured network, price, duration, and accurate JSON-LD
    let resp = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/")
            .insert_header((header::HOST, "chat.erdmko.dev"))
            .to_request(),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let html_bytes = test::read_body(resp).await;
    let html = std::str::from_utf8(&html_bytes).expect("utf-8 html");

    assert!(html.contains("0.002 ETH"));
    assert!(html.contains("Sepolia Testnet"));
    assert!(html.contains("7 days"));
    assert!(html.contains("0x2222222222222222222222222222222222222222"));
    assert!(html.contains("data-payment-chain-id=\"11155111\""));
    assert!(html.contains("data-payment-chain-name=\"Sepolia Testnet\""));
    assert!(html.contains("data-payment-recipient=\"0x2222222222222222222222222222222222222222\""));
    assert!(html.contains("data-payment-min-wei-hex=\"0x71afd498d0000\""));
    assert!(html.contains("data-payment-amount-display=\"0.002 ETH\""));
    assert!(html.contains("data-payment-duration-secs=\"604800\""));
    assert!(html.contains("data-payment-duration-display=\"7 days\""));
    assert!(html.contains("No Phone Number, Email, or KYC"));
    assert!(html.contains("No Bank Cards"));
    assert!(html.contains("Nothing to Install"));
    assert!(html.contains("free off-chain"));
    assert!(html.contains("not end-to-end encrypted"));
    assert!(html.contains("not a privacy or room-access guarantee"));
    assert!(html.contains("<meta property=\"og:site_name\" content=\"ErDmKo Chat\"/>"));
    assert!(
        html.contains("<meta property=\"og:image\" content=\"https://chat.erdmko.dev/static/img/chat/og-card.jpg\"/>")
    );
    assert!(html.contains(
        "<link rel=\"icon\" type=\"image/svg+xml\" href=\"/static/img/chat/favicon.svg\"/>"
    ));
    assert!(html.contains("src=\"/static/img/chat/favicon.svg\""));
    assert!(html.contains("<link rel=\"manifest\" href=\"/static/chat.webmanifest\"/>"));
    assert!(!html.contains("To home page"));
    assert!(!html.contains("avatar@2x.jpg"));
    assert!(!html.contains("Opus"));
    assert!(
        html.contains("<meta name=\"robots\" content=\"index, follow, max-image-preview:large\"/>")
    );
    assert!(html.contains("<link rel=\"canonical\" href=\"https://chat.erdmko.dev/\"/>"));

    // Must not contain unsupported legacy promises or private RPC URL
    let lower_html = html.to_lowercase();
    assert!(!lower_html.contains("encrypted chat rooms"));
    assert!(!lower_html.contains("anonymous access"));
    assert!(!lower_html.contains("optional ethereum wallet"));
    assert!(!lower_html.contains("optional sign-in with ethereum"));
    assert!(!lower_html.contains("publicnode.com"));

    // Parse JSON-LD directly
    let ld_start = html
        .find("<script type=\"application/ld+json\">")
        .expect("JSON-LD script tag present")
        + "<script type=\"application/ld+json\">".len();
    let ld_end = html[ld_start..]
        .find("</script>")
        .expect("closing JSON-LD script tag")
        + ld_start;
    let ld_json: serde_json::Value =
        serde_json::from_str(html[ld_start..ld_end].trim()).expect("JSON-LD must be valid JSON");
    let graph = ld_json["@graph"].as_array().expect("@graph array");
    let web_site = &graph[0];
    assert_eq!(web_site["@type"], "WebSite");
    assert_eq!(web_site["name"], "ErDmKo Chat");
    assert_eq!(web_site["url"], "https://chat.erdmko.dev/");
    let web_app = &graph[1];
    assert_eq!(web_app["@type"], "WebApplication");
    assert_eq!(web_app["url"], "https://chat.erdmko.dev/");
    assert_eq!(
        web_app["image"],
        "https://chat.erdmko.dev/static/img/chat/og-card.jpg"
    );
    assert!(
        web_app["description"]
            .as_str()
            .unwrap()
            .contains("0.002 ETH on Sepolia Testnet for 7 days")
    );
    let faq = &graph[2];
    assert_eq!(faq["@type"], "FAQPage");
    assert_eq!(faq["mainEntity"].as_array().unwrap().len(), 4);

    // 2. Anonymous /?room=general uses noindex, follow + canonical https://chat.erdmko.dev/
    let invite_resp = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/?room=general")
            .insert_header((header::HOST, "chat.erdmko.dev"))
            .to_request(),
    )
    .await;
    assert_eq!(invite_resp.status(), StatusCode::OK);
    let invite_bytes = test::read_body(invite_resp).await;
    let invite_html = std::str::from_utf8(&invite_bytes).unwrap();
    assert!(invite_html.contains("<meta name=\"robots\" content=\"noindex, follow\"/>"));
    assert!(invite_html.contains("<link rel=\"canonical\" href=\"https://chat.erdmko.dev/\"/>"));
    assert!(invite_html.contains("#general"));

    // 3. Anonymous /public/general redirects 303 to /?room=general
    let anon_room_resp = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/public/general")
            .insert_header((header::HOST, "chat.erdmko.dev"))
            .to_request(),
    )
    .await;
    assert_eq!(anon_room_resp.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        anon_room_resp.headers().get(header::LOCATION).unwrap(),
        "/?room=general"
    );

    // 4. Paid authenticated /public/general emits noindex, nofollow (even for curated rooms)
    let wallet = "0x7e5f4552091a69125d5dfcb7b8c2659029395bdf";
    let now_unix = chrono::Utc::now().timestamp();
    let session = {
        let conn = app_ctx.pool.get().unwrap();
        record_payment(
            &conn,
            wallet,
            "0xabcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
            "2000000000000000",
            now_unix,
            7 * 86_400,
        )
        .unwrap();
        create_session(&conn, wallet, now_unix, 3600).unwrap()
    };
    let paid_room_resp = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/public/general")
            .insert_header((header::HOST, "chat.erdmko.dev"))
            .insert_header((
                header::COOKIE,
                format!("{SESSION_COOKIE_NAME}={}", session.token),
            ))
            .to_request(),
    )
    .await;
    assert_eq!(paid_room_resp.status(), StatusCode::OK);
    let paid_room_bytes = test::read_body(paid_room_resp).await;
    let paid_room_html = std::str::from_utf8(&paid_room_bytes).unwrap();
    assert!(paid_room_html.contains("<meta name=\"robots\" content=\"noindex, nofollow\"/>"));
}

#[actix_web::test]
async fn private_room_http_acl_renders_peer_header_for_members_and_403_html_for_non_members() {
    let (templates, css) = load_test_templates_and_css();
    let base_ctx = helpers::setup_ctx();
    let app_ctx = web::Data::new(crate::app::AppCtx {
        static_path: PathBuf::new(),
        pool: base_ctx.pool.clone(),
        css,
    });

    let alice = helpers::wallet_for_label("http_acl_alice");
    let bob = helpers::wallet_for_label("http_acl_bob");
    let charlie = helpers::wallet_for_label("http_acl_charlie");
    let cookie_alice =
        helpers::issue_test_session_cookie_with_nickname(&app_ctx, &alice, true, Some("alice"));
    let cookie_bob =
        helpers::issue_test_session_cookie_with_nickname(&app_ctx, &bob, true, Some("bob"));
    let cookie_charlie =
        helpers::issue_test_session_cookie_with_nickname(&app_ctx, &charlie, true, Some("charlie"));

    let private_room = {
        let mut conn = app_ctx.pool.get().unwrap();
        crate::chat::db::get_or_create_private_pair_room(&mut conn, &alice, &bob).unwrap()
    };
    crate::chat::db::create_room_if_not_exists(&app_ctx, "general")
        .await
        .unwrap();

    let app = test::init_service(
        App::new()
            .app_data(app_ctx.clone())
            .app_data(templates)
            .service(chat_landing_page_handler)
            .service(chat_private_room_page_handler)
            .service(chat_room_page_handler),
    )
    .await;

    let private_uri = format!("/private/{}", private_room.slug);

    // 1. Anonymous request to /private/{slug} redirects 303 to / (no slug leak)
    let anon_resp = test::call_service(
        &app,
        test::TestRequest::get()
            .uri(&private_uri)
            .insert_header((header::HOST, "chat.erdmko.dev"))
            .to_request(),
    )
    .await;
    assert_eq!(anon_resp.status(), StatusCode::SEE_OTHER);
    assert_eq!(anon_resp.headers().get(header::LOCATION).unwrap(), "/");

    // 2. Alice (member) loads /private/{slug} → 200 OK with peer nickname "bob"
    let alice_resp = test::call_service(
        &app,
        test::TestRequest::get()
            .uri(&private_uri)
            .insert_header((header::HOST, "chat.erdmko.dev"))
            .insert_header((header::COOKIE, cookie_alice.clone()))
            .to_request(),
    )
    .await;
    assert_eq!(alice_resp.status(), StatusCode::OK);
    let alice_html = String::from_utf8(test::read_body(alice_resp).await.to_vec()).unwrap();
    assert!(alice_html.contains("Direct chat with bob"));
    assert!(alice_html.contains(&format!("data-room-id=\"{}\"", private_room.slug)));
    assert!(alice_html.contains("<meta name=\"robots\" content=\"noindex, nofollow\"/>"));

    // 3. Bob (member) loads /private/{slug} → 200 OK with peer nickname "alice"
    let bob_resp = test::call_service(
        &app,
        test::TestRequest::get()
            .uri(&private_uri)
            .insert_header((header::HOST, "chat.erdmko.dev"))
            .insert_header((header::COOKIE, cookie_bob))
            .to_request(),
    )
    .await;
    assert_eq!(bob_resp.status(), StatusCode::OK);
    let bob_html = String::from_utf8(test::read_body(bob_resp).await.to_vec()).unwrap();
    assert!(bob_html.contains("Direct chat with alice"));

    // 4. Charlie (non-member) loads /private/{slug} → 403 Forbidden custom HTML page
    let charlie_resp = test::call_service(
        &app,
        test::TestRequest::get()
            .uri(&private_uri)
            .insert_header((header::HOST, "chat.erdmko.dev"))
            .insert_header((header::COOKIE, cookie_charlie.clone()))
            .to_request(),
    )
    .await;
    assert_eq!(charlie_resp.status(), StatusCode::FORBIDDEN);
    let charlie_html = String::from_utf8(test::read_body(charlie_resp).await.to_vec()).unwrap();
    assert!(charlie_html.contains("Access Restricted"));
    assert!(charlie_html.contains("Back to Chat Rooms"));
    assert!(!charlie_html.contains("alice"));
    assert!(!charlie_html.contains("bob"));

    // 5. Accessing a private room via the public /public/{slug} route returns 403 for everyone
    let public_route_uri = format!("/public/{}", private_room.slug);
    for cookie in [cookie_alice.clone(), cookie_charlie.clone()] {
        let resp = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(&public_route_uri)
                .insert_header((header::HOST, "chat.erdmko.dev"))
                .insert_header((header::COOKIE, cookie))
                .to_request(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    // 6. Non-existent or public slug on /private/{slug} returns 403 without creating a room
    let ghost_slug = "ghostroom1234567890abcdef";
    let ghost_resp = test::call_service(
        &app,
        test::TestRequest::get()
            .uri(&format!("/private/{ghost_slug}"))
            .insert_header((header::HOST, "chat.erdmko.dev"))
            .insert_header((header::COOKIE, cookie_alice.clone()))
            .to_request(),
    )
    .await;
    assert_eq!(ghost_resp.status(), StatusCode::FORBIDDEN);
    let ghost_count: i64 = {
        let conn = app_ctx.pool.get().unwrap();
        conn.query_row(
            format!(
                "SELECT COUNT(*) FROM {} WHERE slug = ?1",
                crate::chat::db::CHAT_ROOMS_TABLE
            )
            .as_str(),
            (ghost_slug,),
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        ghost_count, 0,
        "GET /private/{{slug}} must not auto-create rooms"
    );

    let public_via_private_resp = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/private/general")
            .insert_header((header::HOST, "chat.erdmko.dev"))
            .insert_header((header::COOKIE, cookie_alice))
            .to_request(),
    )
    .await;
    assert_eq!(public_via_private_resp.status(), StatusCode::FORBIDDEN);
}

#[actix_web::test]
async fn head_requests_return_headers_only_with_empty_body() {
    let (templates, css) = load_test_templates_and_css();
    let base_ctx = helpers::setup_ctx();
    let app_ctx = web::Data::new(crate::app::AppCtx {
        static_path: PathBuf::new(),
        pool: base_ctx.pool.clone(),
        css,
    });

    let app = test::init_service(
        App::new()
            .app_data(app_ctx)
            .app_data(templates)
            .service(crate::pages::robots_txt_handler)
            .service(crate::pages::sitemap_xml_handler)
            .service(
                web::scope("")
                    .guard(crate::pages::chat_host_guard())
                    .service(chat_landing_page_handler)
                    .service(chat_private_room_page_handler)
                    .service(chat_room_page_handler),
            )
            .service(
                web::scope("")
                    .guard(crate::pages::apex_host_guard())
                    .service(crate::pages::main_page_handler)
                    .service(legacy_chat_landing_redirect_handler),
            ),
    )
    .await;

    for (host, uri, expected_ct) in [
        ("chat.erdmko.dev", "/", "text/html; charset=utf-8"),
        (
            "chat.erdmko.dev",
            "/robots.txt",
            "text/plain; charset=utf-8",
        ),
        (
            "chat.erdmko.dev",
            "/sitemap.xml",
            "application/xml; charset=utf-8",
        ),
        ("erdmko.dev", "/", "text/html; charset=utf-8"),
        ("erdmko.dev", "/robots.txt", "text/plain; charset=utf-8"),
        (
            "erdmko.dev",
            "/sitemap.xml",
            "application/xml; charset=utf-8",
        ),
    ] {
        let resp = test::call_service(
            &app,
            test::TestRequest::with_uri(uri)
                .method(actix_web::http::Method::HEAD)
                .insert_header((header::HOST, host))
                .to_request(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK, "HEAD {host}{uri}");
        assert_eq!(
            resp.headers().get(header::CONTENT_TYPE).unwrap(),
            expected_ct,
            "HEAD {host}{uri} Content-Type"
        );
        assert!(
            test::read_body(resp).await.is_empty(),
            "HEAD {host}{uri} must return empty body"
        );
    }

    // Redirects on HEAD also return status + Location header with empty body
    let legacy_head = test::call_service(
        &app,
        test::TestRequest::with_uri("/chat?room=general")
            .method(actix_web::http::Method::HEAD)
            .insert_header((header::HOST, "erdmko.dev"))
            .to_request(),
    )
    .await;
    assert_eq!(legacy_head.status(), StatusCode::MOVED_PERMANENTLY);
    assert_eq!(
        legacy_head.headers().get(header::LOCATION).unwrap(),
        "https://chat.erdmko.dev/?room=general"
    );
    assert!(test::read_body(legacy_head).await.is_empty());

    let room_head = test::call_service(
        &app,
        test::TestRequest::with_uri("/public/general")
            .method(actix_web::http::Method::HEAD)
            .insert_header((header::HOST, "chat.erdmko.dev"))
            .to_request(),
    )
    .await;
    assert_eq!(room_head.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        room_head.headers().get(header::LOCATION).unwrap(),
        "/?room=general"
    );
    assert!(test::read_body(room_head).await.is_empty());
}
