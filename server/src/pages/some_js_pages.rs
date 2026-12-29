use actix_web::{HttpRequest, HttpResponse, Result, get};
use tera::Context;

use super::utils;

#[get("/tetris")]
pub async fn tetris_page_handler(req: HttpRequest) -> Result<HttpResponse> {
    let mut ctx = Context::new();
    ctx.insert("game_name", "Tetris");
    ctx.insert("bundle_name", "tetris");
    return utils::render(req, "js_bundle_page.html", &ctx).await;
}

#[get("/tennis")]
pub async fn tennis_page_handler(req: HttpRequest) -> Result<HttpResponse> {
    let mut ctx = Context::new();
    ctx.insert("game_name", "Tennis");
    ctx.insert("bundle_name", "tennis");
    return utils::render(req, "js_bundle_page.html", &ctx).await;
}
