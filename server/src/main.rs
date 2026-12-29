use actix_files;
use actix_web::dev::ServiceRequest;
use actix_web::http::header;
use actix_web::{App, HttpServer, guard, middleware, web};
use actix_web_grants::GrantsMiddleware;
use db::check_token;
use env_logger;
use log::info;
use std::collections::HashSet;
use std::io::{Error, ErrorKind};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::{env, fs, option_env};
use tera::Tera;

pub mod app;
pub mod attachments;
pub mod auth;
pub mod chat;
pub mod db;
pub mod generated;
pub mod pages;
pub mod telemetry;
pub mod version;
pub mod voice;

static TEMPLATES_GLOB: &str = "templates/*";
static BASE_PATH: Option<&'static str> = option_env!("BASE_PATH");
static BAZEL_STATIC: Option<&'static str> = option_env!("BAZEL_STATIC");

async fn get_static_from_root(
    ctx: web::Data<app::AppCtx>,
    req: actix_web::HttpRequest,
) -> actix_web::Result<actix_files::NamedFile> {
    match req.match_pattern() {
        Some(pattern) => {
            let mut full_path = ctx.static_path.clone();
            let path_list: Vec<&str> = pattern.split("/").collect();
            let file_name = path_list.last().unwrap_or(&"robots.txt");
            if pages::domains::is_chat_request(&req) {
                match *file_name {
                    "favicon.ico" => {
                        full_path.push("img/chat/favicon.ico");
                        return Ok(actix_files::NamedFile::open(full_path)?);
                    }
                    "site.webmanifest" => {
                        full_path.push("chat.webmanifest");
                        return Ok(actix_files::NamedFile::open(full_path)?);
                    }
                    _ => {}
                }
            }
            full_path.push(file_name);
            Ok(actix_files::NamedFile::open(full_path)?)
        }
        None => Err(actix_web::error::ErrorBadRequest("Wrong match")),
    }
}
const ROLE_ADMIN: &str = "ROLE_ADMIN";

async fn extract(req: &ServiceRequest) -> Result<HashSet<String>, actix_web::Error> {
    let headers = req.headers();
    let auth_header = headers.get(header::AUTHORIZATION);
    if let Some(token_header) = auth_header {
        let app_data: &web::Data<app::AppCtx> = req.app_data().expect("app broken");
        let token_str = token_header.to_str().expect("token is not str");
        let token_check_result = check_token(app_data, token_str).await?;
        if !token_check_result {
            return Ok(HashSet::default());
        }
        Ok(HashSet::from([ROLE_ADMIN.to_string()]))
    } else {
        Ok(HashSet::default())
    }
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    env_logger::init_from_env(env_logger::Env::new().default_filter_or("info"));
    info!(
        "Version: branch={} commit={} dirty={} build_time={}",
        version::branch(),
        version::short_commit(version::commit()),
        version::dirty(),
        version::build_time()
    );
    let current_dir = env::current_dir().unwrap();
    let current_dir_str = current_dir.to_str().unwrap();
    info!("Starting http server from directory '{}'", &current_dir_str);
    voice::init();
    let voice_cfg = voice::VoiceConfig::from_env();
    info!(
        "Voice config: public_ip={} rtp_ports={}–{}",
        voice_cfg.public_ip, voice_cfg.rtp_port_min, voice_cfg.rtp_port_max
    );
    voice::init_rtc(&voice_cfg);
    let payment_cfg = auth::payment::PaymentConfig::from_env();
    info!(
        "Payment config: chain_id={} recipient={} min_payment_wei={} access_duration_secs={}",
        payment_cfg.chain_id,
        payment_cfg.recipient_address,
        payment_cfg.min_payment_wei,
        payment_cfg.access_duration_secs
    );
    let base_path = BASE_PATH.unwrap_or(&current_dir_str);
    let mut static_path = PathBuf::from(&base_path);
    let mut templates_path = PathBuf::from(&base_path);
    match BAZEL_STATIC {
        Some(bazel_path) => {
            info!("Is bazel build info - '{}'", bazel_path);
            static_path.push("assets");
            templates_path.push(bazel_path)
        }
        None => static_path.push("static"),
    }
    info!("Static path '{:?}'", static_path);
    let css_path = static_path.join("css/minified/style.module.json");
    info!("Loading CSS map from '{:?}'", css_path);
    let css = serde_json::from_str::<serde_json::Value>(
        &fs::read_to_string(&css_path)
            .map_err(|e| Error::new(ErrorKind::Other, format!("CSS map error: {e}")))?,
    )
    .map_err(|e| Error::new(ErrorKind::Other, format!("CSS map parse error: {e}")))?;
    info!(
        "CSS map loaded ({} classes)",
        css.as_object().map_or(0, |m| m.len())
    );
    let mut base_dir = templates_path.clone();
    templates_path.push(&TEMPLATES_GLOB);
    let host = env::var("HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let port: u16 = env::var("PORT")
        .unwrap_or_else(|_| "8080".to_string())
        .parse()
        .unwrap();
    let tera_path = &templates_path.to_str().unwrap();
    info!("Templates start {:?}", tera_path);
    let tera = Tera::new(tera_path).unwrap();
    info!("Templates done");
    let templates = Arc::new(RwLock::new(tera));
    info!("Srating server host '{}' port '{}'", host, port);
    let pool = db::init_db(&mut base_dir).await.map_err(|e| {
        info!("DB error {:?}", e);
        Error::new(ErrorKind::Other, "Pool error")
    })?;
    info!("DB pool is ready");
    let telemetry_sink = Arc::new(telemetry::StdoutTelemetrySink);
    let telemetry_state = web::Data::new(telemetry::TelemetryState::with_sink(telemetry_sink));
    HttpServer::new(move || {
        let auth = GrantsMiddleware::with_extractor(extract);
        App::new()
            .app_data(web::Data::new(app::AppCtx {
                static_path: static_path.clone(),
                pool: pool.clone(),
                css: css.clone(),
            }))
            .app_data(web::Data::new(payment_cfg.clone()))
            .app_data(telemetry_state.clone())
            .wrap(middleware::NormalizePath::trim())
            .wrap(middleware::Compress::default())
            .wrap(middleware::Logger::default())
            .wrap(auth)
            .app_data(templates.clone())
            .route(
                "/version",
                web::route()
                    .guard(guard::Any(guard::Get()).or(guard::Head()))
                    .to(version::version_handler),
            )
            .service(telemetry::post_telemetry_handler)
            .service(pages::robots_txt_handler)
            .service(pages::sitemap_xml_handler)
            .service(actix_files::Files::new("/static", &static_path).show_files_listing())
            .route(
                "/favicon.ico",
                web::route()
                    .guard(guard::Any(guard::Get()).or(guard::Head()))
                    .to(get_static_from_root),
            )
            .route(
                "/site.webmanifest",
                web::route()
                    .guard(guard::Any(guard::Get()).or(guard::Head()))
                    .to(get_static_from_root),
            )
            .route(
                "/browserconfig.xml",
                web::route()
                    .guard(guard::Any(guard::Get()).or(guard::Head()))
                    .to(get_static_from_root),
            )
            .service(
                web::scope("")
                    .guard(pages::chat_host_guard())
                    .service(pages::chat_landing_page_handler)
                    .service(pages::chat_private_room_page_handler)
                    .service(pages::chat_room_page_handler)
                    .service(pages::chat_ws_page_handler)
                    .service(pages::post_auth_nonce_handler)
                    .service(pages::post_auth_verify_handler)
                    .service(pages::get_auth_session_handler)
                    .service(pages::post_auth_logout_handler)
                    .service(pages::post_auth_claim_payment_handler)
                    .service(pages::post_auth_nickname_handler),
            )
            .service(
                web::scope("")
                    .guard(pages::apex_host_guard())
                    .service(pages::main_page_handler)
                    .service(pages::random_page_handler)
                    .service(pages::base64_page_handler)
                    .service(pages::image_page_handler)
                    .service(pages::post_task_page_handler)
                    .service(pages::post_task_status_handler)
                    .service(pages::get_task_page_handler)
                    .service(pages::post_image_upload_handler)
                    .service(pages::tetris_page_handler)
                    .service(pages::tennis_page_handler)
                    .service(pages::legacy_chat_landing_redirect_handler)
                    .service(pages::legacy_chat_private_room_redirect_handler)
                    .service(pages::legacy_chat_room_redirect_handler)
                    .service(pages::month_page_handler)
                    .service(pages::month_no_page_handler)
                    .service(pages::slugify_page_handler),
            )
    })
    .bind((host, port))?
    .run()
    .await
}
