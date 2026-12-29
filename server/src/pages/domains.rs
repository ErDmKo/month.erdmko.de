use actix_web::HttpRequest;
use actix_web::dev::RequestHead;
use actix_web::guard::{self, Guard};
use actix_web::http::header;

pub const DEFAULT_APEX_DOMAIN: &str = "erdmko.dev";
pub const DEFAULT_CHAT_DOMAIN: &str = "chat.erdmko.dev";

fn read_configured_raw(
    env_key: &str,
    compile_default: Option<&'static str>,
    fallback: &str,
) -> String {
    std::env::var(env_key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| compile_default.map(str::to_string))
        .unwrap_or_else(|| fallback.to_string())
}

pub fn strip_scheme_and_path(raw: &str) -> &str {
    let trimmed = raw.trim().trim_end_matches('/');
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    without_scheme.split('/').next().unwrap_or("")
}

pub fn strip_port(host: &str) -> &str {
    let trimmed = host.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            return &trimmed[..=end + 1];
        }
        return trimmed;
    }
    trimmed.split(':').next().unwrap_or("")
}

fn format_origin(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    }
}

pub fn chat_domain() -> String {
    let raw = read_configured_raw(
        "CHAT_DOMAIN",
        option_env!("CHAT_DOMAIN"),
        DEFAULT_CHAT_DOMAIN,
    );
    strip_scheme_and_path(&raw).to_ascii_lowercase()
}

pub fn apex_origin() -> String {
    let raw = read_configured_raw("DOMAIN", option_env!("DOMAIN"), DEFAULT_APEX_DOMAIN);
    format_origin(&raw)
}

pub fn chat_origin() -> String {
    let raw = read_configured_raw(
        "CHAT_DOMAIN",
        option_env!("CHAT_DOMAIN"),
        DEFAULT_CHAT_DOMAIN,
    );
    format_origin(&raw)
}

pub fn request_host(head: &RequestHead) -> &str {
    if let Some(host) = head
        .headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        return host;
    }
    head.uri.authority().map(|a| a.as_str()).unwrap_or("")
}

pub fn is_chat_host_str(host: &str) -> bool {
    let host_only = strip_port(host).to_ascii_lowercase();
    if host_only.is_empty() {
        return false;
    }
    let configured = chat_domain();
    let configured_host = strip_port(&configured);
    host_only == configured_host || host_only == "chat.localhost"
}

pub fn is_chat_request(req: &HttpRequest) -> bool {
    is_chat_host_str(request_host(req.head()))
}

pub fn chat_host_guard() -> impl Guard {
    guard::fn_guard(|ctx| is_chat_host_str(request_host(ctx.head())))
}

pub fn apex_host_guard() -> impl Guard {
    guard::fn_guard(|ctx| !is_chat_host_str(request_host(ctx.head())))
}

pub fn site_url_for_req(req: &HttpRequest) -> String {
    if is_chat_request(req) {
        chat_origin()
    } else {
        apex_origin()
    }
}

/// Target origin for redirecting apex `/chat*` links and homepage links to the Chat sub-product.
/// Uses `http(s)://chat.localhost[:port]` for local dev/E2E requests on `localhost` / `127.0.0.1`,
/// and the configured `CHAT_DOMAIN` origin (`https://chat.erdmko.dev`) in production.
pub fn chat_redirect_origin_for_req(req: &HttpRequest) -> String {
    let host = request_host(req.head()).trim();
    let host_only = strip_port(host).to_ascii_lowercase();
    if host_only == "localhost" || host_only == "127.0.0.1" {
        let port_suffix = host
            .strip_prefix(&host[..host_only.len()])
            .filter(|rest| rest.starts_with(':'))
            .unwrap_or("");
        let scheme = req
            .headers()
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| *s == "http" || *s == "https")
            .unwrap_or("http");
        return format!("{scheme}://chat.localhost{port_suffix}");
    }
    chat_origin()
}
