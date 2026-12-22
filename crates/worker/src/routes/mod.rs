pub mod admin;
pub mod arena;
pub mod dashboard;
pub mod hall_of_fame;
pub mod logs;
pub mod profiles;
pub mod push;
pub mod quests;
pub mod rules;
pub mod scoring_admin;
pub mod wrapped;

use crate::auth::AuthUser;
use crate::db::{load_nav_daily_status, NavDailyStatus};
use crate::wrapped::load_nav_wrapped_link;
use askama::Template;
use fitness_scoring::ScoringConfig;
use worker::{D1Database, Headers, Response, Result};

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct NavContext {
    pub active_tab: &'static str,
    pub user_label: String,
    pub athlete_name: Option<String>,
    pub athlete_id: Option<i64>,
    pub is_organizer: bool,
    pub is_authenticated: bool,
    pub is_dev_mode: bool,
    pub daily_status: Option<NavDailyStatus>,
    pub wrapped_nav_url: Option<String>,
    pub wrapped_nav_label: Option<String>,
}

impl NavContext {
    pub fn from_user(user: &AuthUser, active_tab: &'static str) -> Self {
        Self::from_user_with_status(user, active_tab, None)
    }

    pub fn from_user_with_status(
        user: &AuthUser,
        active_tab: &'static str,
        daily_status: Option<NavDailyStatus>,
    ) -> Self {
        Self {
            active_tab,
            user_label: user.username.clone(),
            athlete_name: user.athlete.as_ref().map(|a| a.display_name.clone()),
            athlete_id: user.athlete.as_ref().map(|a| a.id),
            is_organizer: user.is_organizer,
            is_authenticated: true,
            is_dev_mode: user.is_dev_mode,
            daily_status,
            wrapped_nav_url: None,
            wrapped_nav_label: None,
        }
    }

    pub fn with_wrapped_link(mut self, link: Option<(String, String)>) -> Self {
        if let Some((url, label)) = link {
            self.wrapped_nav_url = Some(url);
            self.wrapped_nav_label = Some(label);
        }
        self
    }

    pub async fn load_for_user(
        db: &D1Database,
        user: &AuthUser,
        active_tab: &'static str,
        scoring_opt: Option<&ScoringConfig>,
    ) -> Result<Self> {
        let status = load_nav_daily_status(db, user.athlete.as_ref(), scoring_opt).await?;
        let wrapped_link = load_nav_wrapped_link(db, user.is_organizer)
            .await
            .unwrap_or(None);
        Ok(Self::from_user_with_status(user, active_tab, status).with_wrapped_link(wrapped_link))
    }

    pub fn unauthenticated() -> Self {
        Self {
            active_tab: "login",
            user_label: String::new(),
            athlete_name: None,
            athlete_id: None,
            is_organizer: false,
            is_authenticated: false,
            is_dev_mode: false,
            daily_status: None,
            wrapped_nav_url: None,
            wrapped_nav_label: None,
        }
    }
}

#[derive(Template)]
#[template(path = "partials/daily_status_bar.html")]
pub struct DailyStatusBarPartial {
    pub status: Option<NavDailyStatus>,
    pub oob: bool,
}

pub fn render_daily_status_oob(status: Option<NavDailyStatus>) -> Result<String> {
    let tpl = DailyStatusBarPartial { status, oob: true };
    tpl.render()
        .map_err(|e| worker::Error::RustError(format!("Template render error: {e}")))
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
    render_html_with_oob(tpl, "", status)
}

pub fn render_html_with_oob<T: Template>(tpl: &T, oob_html: &str, status: u16) -> Result<Response> {
    render_html_with_oob_and_trigger(tpl, oob_html, None, status)
}

pub fn render_html_with_oob_and_trigger<T: Template>(
    tpl: &T,
    oob_html: &str,
    hx_trigger_after_swap: Option<&str>,
    status: u16,
) -> Result<Response> {
    let mut html = tpl
        .render()
        .map_err(|e| worker::Error::RustError(format!("Template render error: {e}")))?;
    if !oob_html.is_empty() {
        html.push('\n');
        html.push_str(oob_html);
    }
    let headers = Headers::new();
    headers.set("Content-Type", "text/html; charset=utf-8")?;
    headers.set("Cache-Control", "no-store")?;
    if let Some(trigger) = hx_trigger_after_swap {
        headers.set("HX-Trigger-After-Swap", trigger)?;
    }
    Ok(Response::from_html(html)?
        .with_headers(headers)
        .with_status(status))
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
