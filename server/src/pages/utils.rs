use actix_web::{
    HttpRequest, HttpResponse, Result, error,
    http::{Method, StatusCode},
    web,
};
use log::error;
use std::sync::{Arc, RwLock};
use tera::{Context, Tera};

use super::domains;
use crate::app::AppCtx;
use crate::version;

pub fn site_url_for_req(req: &HttpRequest) -> String {
    domains::site_url_for_req(req)
}

pub async fn render(req: HttpRequest, template: &str, ctx: &Context) -> Result<HttpResponse> {
    render_with_status(req, StatusCode::OK, template, ctx).await
}

pub async fn render_with_status(
    req: HttpRequest,
    status: StatusCode,
    template: &str,
    ctx: &Context,
) -> Result<HttpResponse> {
    if req.method() == Method::HEAD {
        return Ok(HttpResponse::build(status)
            .content_type("text/html; charset=utf-8")
            .finish());
    }
    let tera_data: Option<&Arc<RwLock<Tera>>> = req.app_data();
    let app_ctx: Option<&web::Data<AppCtx>> = req.app_data();
    if let (Some(eng), Some(app)) = (tera_data, app_ctx) {
        let engine = eng.read().unwrap();
        let mut ctx = ctx.clone();
        ctx.insert("css", &app.css);
        if !ctx.contains_key("asset_version") {
            ctx.insert("asset_version", version::short_commit(version::commit()));
        }
        let base = site_url_for_req(&req);
        if !ctx.contains_key("site_url") {
            ctx.insert("site_url", &base);
        }
        if !ctx.contains_key("canonical_url") {
            let path = req.path();
            let canonical = if path.is_empty() || path == "/" {
                format!("{base}/")
            } else {
                format!("{base}{path}")
            };
            ctx.insert("canonical_url", &canonical);
        }
        let body = engine.render(template, &ctx);
        return match body {
            Ok(v) => Ok(HttpResponse::build(status)
                .content_type("text/html; charset=utf-8")
                .body(v)),
            Err(e) => {
                error!("Template error {:?}", e);
                Err(error::ErrorBadRequest("Template error"))
            }
        };
    }
    Err(error::ErrorBadRequest("Error"))
}
