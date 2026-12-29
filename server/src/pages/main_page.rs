use actix_web::http::Method;
use actix_web::{HttpRequest, HttpResponse, Responder, route};
use chrono::{Datelike, Local};
use serde::Serialize;
use tera::Context;

use super::{domains, utils};

#[derive(Serialize)]
struct MainPageContext<T> {
    addreses: Vec<T>,
    tools: Vec<T>,
    games: Vec<T>,
    is_snow: bool,
}

#[derive(Serialize)]
struct MainPageLink {
    name: &'static str,
    href: &'static str,
    text: &'static str,
}

#[derive(Serialize)]
struct MainPageLinkString {
    name: String,
    href: String,
    text: String,
}

impl From<MainPageLink> for MainPageLinkString {
    fn from(link: MainPageLink) -> Self {
        Self {
            name: link.name.to_string(),
            href: link.href.to_string(),
            text: link.text.to_string(),
        }
    }
}

impl From<MainPageContext<MainPageLink>> for MainPageContext<MainPageLinkString> {
    fn from(context: MainPageContext<MainPageLink>) -> Self {
        Self {
            addreses: context.addreses.into_iter().map(Into::into).collect(),
            tools: context.tools.into_iter().map(Into::into).collect(),
            games: context.games.into_iter().map(Into::into).collect(),
            is_snow: context.is_snow,
        }
    }
}

fn get_page_ctx(chat_href: String) -> MainPageContext<MainPageLinkString> {
    let page_info = MainPageContext {
        is_snow: match Local::now().month() {
            12 | 1 | 2 => true,
            _ => false,
        },
        addreses: vec![
            MainPageLink {
                name: "Email",
                href: "mailto:erdmko@gmail.com",
                text: "erdmko@gmail.com",
            },
            MainPageLink {
                name: "Telegram",
                href: "https://t.me/erdmko",
                text: "//t.me/erdmko",
            },
            MainPageLink {
                name: "GitHub",
                href: "https://github.com/ErDmKo",
                text: "//github.com/ErDmKo",
            },
            MainPageLink {
                name: "LinkedIn",
                href: "https://www.linkedin.com/in/erdmko/",
                text: "//www.linkedin.com/in/erdmko/",
            },
            MainPageLink {
                name: "X",
                href: "https://x.com/ErDmKo",
                text: "//x.com/ErDmKo",
            },
            MainPageLink {
                name: "Twitch",
                href: "https://www.twitch.tv/erdmko",
                text: "//twitch.tv/erdmko",
            },
            MainPageLink {
                name: "My personal blog",
                href: "/blog",
                text: "/blog",
            },
        ],
        tools: vec![
            MainPageLink {
                name: "Base64 ecoder/decoder",
                href: "/base64",
                text: "base64",
            },
            MainPageLink {
                name: "Random generator",
                href: "/random",
                text: "Random",
            },
            MainPageLink {
                name: "Months names",
                href: "/month",
                text: "Month",
            },
            MainPageLink {
                name: "Slug generator",
                href: "/slugify",
                text: "Slugify",
            },
            MainPageLink {
                name: "Catalog of items",
                href: "/catalog",
                text: "Catalog",
            },
        ],
        games: vec![
            MainPageLink {
                name: "Tetris game",
                href: "/tetris",
                text: "tetris 🟥🟥🟥",
            },
            MainPageLink {
                name: "Ping pong game",
                href: "/tennis",
                text: "Tennis 🏓",
            },
        ],
    };
    let mut string_context: MainPageContext<MainPageLinkString> = page_info.into();
    string_context.tools.push(MainPageLinkString {
        name: "WebRTC voice & chat rooms".to_string(),
        href: chat_href,
        text: "Open chat".to_string(),
    });
    return string_context;
}

#[route("/", method = "GET", method = "HEAD")]
pub async fn main_page_handler(req: HttpRequest) -> impl Responder {
    let chat_href = format!("{}/", domains::chat_redirect_origin_for_req(&req));
    let page_ctx = get_page_ctx(chat_href);
    let ctx = Context::from_serialize(page_ctx).unwrap();
    return utils::render(req, "main.html", &ctx).await;
}

#[route("/robots.txt", method = "GET", method = "HEAD")]
pub async fn robots_txt_handler(req: HttpRequest) -> HttpResponse {
    if req.method() == Method::HEAD {
        return HttpResponse::Ok()
            .content_type("text/plain; charset=utf-8")
            .finish();
    }
    let base = domains::site_url_for_req(&req);
    let body = if domains::is_chat_request(&req) {
        format!(
            "User-agent: *\nAllow: /\nDisallow: /auth/\nDisallow: /ws/\nDisallow: /telemetry\nDisallow: /public/\nDisallow: /private/\n\nSitemap: {base}/sitemap.xml\n"
        )
    } else {
        format!(
            "User-agent: *\nAllow: /\nDisallow: /api/\nDisallow: /ws/\nDisallow: /telemetry\n\nSitemap: {base}/sitemap.xml\n"
        )
    };
    HttpResponse::Ok()
        .content_type("text/plain; charset=utf-8")
        .body(body)
}

#[route("/sitemap.xml", method = "GET", method = "HEAD")]
pub async fn sitemap_xml_handler(req: HttpRequest) -> HttpResponse {
    if req.method() == Method::HEAD {
        return HttpResponse::Ok()
            .content_type("application/xml; charset=utf-8")
            .finish();
    }
    let (base, static_paths): (String, &[&str]) = if domains::is_chat_request(&req) {
        (domains::chat_origin(), &["/"])
    } else {
        (
            domains::apex_origin(),
            &[
                "/", "/base64", "/random", "/month", "/slugify", "/tetris", "/tennis",
            ],
        )
    };
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for path in static_paths {
        xml.push_str(&format!("  <url><loc>{base}{path}</loc></url>\n"));
    }
    xml.push_str("</urlset>\n");
    HttpResponse::Ok()
        .content_type("application/xml; charset=utf-8")
        .body(xml)
}
