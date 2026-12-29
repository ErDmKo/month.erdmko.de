use actix_web::{HttpRequest, HttpResponse, Result, route};
use tera::Context;

use super::utils;

#[route("/tetris", method = "GET", method = "HEAD")]
pub async fn tetris_page_handler(req: HttpRequest) -> Result<HttpResponse> {
    let mut ctx = Context::new();
    ctx.insert("game_name", "Tetris");
    ctx.insert("bundle_name", "tetris");
    return utils::render(req, "js_bundle_page.html", &ctx).await;
}

#[route("/tennis", method = "GET", method = "HEAD")]
pub async fn tennis_page_handler(req: HttpRequest) -> Result<HttpResponse> {
    let mut ctx = Context::new();
    ctx.insert("game_name", "Tennis");
    ctx.insert("bundle_name", "tennis");
    return utils::render(req, "js_bundle_page.html", &ctx).await;
}
