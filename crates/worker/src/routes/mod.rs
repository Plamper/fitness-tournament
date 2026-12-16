pub mod admin;
pub mod dashboard;
pub mod hall_of_fame;
pub mod logs;
pub mod profiles;
pub mod quests;
pub mod rules;
pub mod scoring_admin;

use crate::auth::AuthUser;
use askama::Template;
use worker::{Headers, Response, Result};

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct NavContext {
    pub active_tab: &'static str,
    pub user_label: String,
    pub athlete_name: Option<String>,
    pub is_organizer: bool,
    pub is_authenticated: bool,
    pub is_dev_mode: bool,
}

impl NavContext {
    pub fn from_user(user: &AuthUser, active_tab: &'static str) -> Self {
        Self {
            active_tab,
            user_label: user.username.clone(),
            athlete_name: user.athlete.as_ref().map(|a| a.display_name.clone()),
            is_organizer: user.is_organizer,
            is_authenticated: true,
            is_dev_mode: user.is_dev_mode,
        }
    }

    pub fn unauthenticated() -> Self {
        Self {
            active_tab: "login",
            user_label: String::new(),
            athlete_name: None,
            is_organizer: false,
            is_authenticated: false,
            is_dev_mode: false,
        }
    }
}

#[derive(Template)]
#[template(path = "error.html")]
struct ErrorTemplate {
    nav: NavContext,
    code: u16,
    title: String,
    message: String,
}

pub fn render_html<T: Template>(tpl: &T, status: u16) -> Result<Response> {
    let html = tpl
        .render()
        .map_err(|e| worker::Error::RustError(format!("Template render error: {e}")))?;
    let headers = Headers::new();
    headers.set("Content-Type", "text/html; charset=utf-8")?;
    headers.set("Cache-Control", "no-store")?;
    Ok(Response::from_html(html)?.with_headers(headers).with_status(status))
}

pub fn render_error(
    user: Option<&AuthUser>,
    code: u16,
    title: &str,
    message: &str,
) -> Result<Response> {
    let nav = user
        .map(|u| NavContext::from_user(u, ""))
        .unwrap_or_else(NavContext::unauthenticated);
    let tpl = ErrorTemplate {
        nav,
        code,
        title: title.to_string(),
        message: message.to_string(),
    };
    render_html(&tpl, code)
}
