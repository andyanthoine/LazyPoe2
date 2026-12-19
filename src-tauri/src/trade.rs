//! Price check results from the official trade site's public API (search, then fetch the
//! cheapest listings). Called from here and not from the webview, which the trade site doesn't
//! allow (no CORS). Only on the user's request (opening the price check, or its Search button),
//! two requests a check, within the limits the trade site sends back in its headers.
//!
//! With the user's trade-site login (opt-in, trade_session.rs), listings come with their
//! "Travel to Hideout" ticket, and one click sends it, as the trade site's button does.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::AppHandle;
use tauri_plugin_http::reqwest;

const API: &str = "https://www.pathofexile.com/api/trade2";
/// Listings fetched in one request (the API's maximum).
const FETCH_MAX: usize = 10;

/// One limit: at most `max` requests in `period`.
#[derive(Clone, Copy)]
struct Rule {
    max: usize,
    period: Duration,
}

/// The limits of one kind of request (search or fetch), as the trade site last gave them.
struct Limiter {
    rules: Vec<Rule>,
    sent: VecDeque<Instant>,
    blocked_until: Option<Instant>,
}

impl Limiter {
    fn new(rules: &[(usize, u64)]) -> Self {
        Self {
            rules: rules.iter().map(|&(max, secs)| Rule { max, period: Duration::from_secs(secs) }).collect(),
            sent: VecDeque::new(),
            blocked_until: None,
        }
    }

    /// Seconds to wait before the next request, or None when it can go now.
    fn wait(&mut self, now: Instant) -> Option<u64> {
        if let Some(until) = self.blocked_until {
            if until > now {
                return Some((until - now).as_secs() + 1);
            }
            self.blocked_until = None;
        }
        let longest = self.rules.iter().map(|r| r.period).max().unwrap_or_default();
        while self.sent.front().is_some_and(|&t| now.duration_since(t) > longest) {
            self.sent.pop_front();
        }
        self.rules
            .iter()
            .filter_map(|rule| {
                let recent: Vec<_> = self.sent.iter().filter(|&&t| now.duration_since(t) < rule.period).collect();
                // One request of margin: other tools of the user (the trade site itself) count too.
                (recent.len() + 1 >= rule.max.max(2)).then(|| (rule.period - now.duration_since(*recent[0])).as_secs() + 1)
            })
            .max()
    }

    /// Reads the limits from a response: "X-Rate-Limit-Ip: 5:10:60,15:60:300" (max:period:penalty).
    fn learn(&mut self, headers: &reqwest::header::HeaderMap, now: Instant) {
        let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
        let Some(policies) = text("x-rate-limit-rules") else { return };
        let mut rules = Vec::new();
        for policy in policies.split(',').map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty()) {
            let parse = |s: String| -> Vec<Vec<u64>> {
                s.split(',').map(|r| r.split(':').filter_map(|n| n.trim().parse().ok()).collect()).collect()
            };
            let limits = text(&format!("x-rate-limit-{policy}")).map(parse).unwrap_or_default();
            let states = text(&format!("x-rate-limit-{policy}-state")).map(parse).unwrap_or_default();
            for (i, limit) in limits.iter().enumerate() {
                let [max, period, ..] = limit[..] else { continue };
                rules.push(Rule { max: max as usize, period: Duration::from_secs(period) });
                // Already restricted (state's third number): wait as long as the site says.
                if let Some(&[_, _, restricted]) = states.get(i).map(|s| &s[..])
                    && restricted > 0
                {
                    let until = now + Duration::from_secs(restricted);
                    self.blocked_until = Some(self.blocked_until.map_or(until, |prev| prev.max(until)));
                }
            }
        }
        if !rules.is_empty() {
            self.rules = rules;
        }
    }
}

struct Limits {
    search: Limiter,
    fetch: Limiter,
    whisper: Limiter,
    exchange: Limiter,
}

/// The kinds of request, each with its own limits on the trade site.
#[derive(Clone, Copy)]
enum Kind {
    Search,
    Fetch,
    Whisper,
    Exchange,
}

static LIMITS: Mutex<Option<Limits>> = Mutex::new(None);

/// Clears learned rate-limit state (called when the user logs in or out, since Account and IP
/// rate limits differ).
pub fn reset_limits() {
    *LIMITS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn with_limiter<T>(kind: Kind, f: impl FnOnce(&mut Limiter) -> T) -> T {
    let mut limits = LIMITS.lock().unwrap_or_else(|e| e.into_inner());
    // Until the site tells its own: about what it allows today, on the safe side.
    let limits = limits.get_or_insert_with(|| Limits {
        search: Limiter::new(&[(5, 10), (15, 60), (30, 300)]),
        fetch: Limiter::new(&[(12, 4), (16, 12)]),
        whisper: Limiter::new(&[(10, 10)]),
        exchange: Limiter::new(&[(5, 15), (10, 90), (30, 300)]),
    });
    f(match kind {
        Kind::Search => &mut limits.search,
        Kind::Fetch => &mut limits.fetch,
        Kind::Whisper => &mut limits.whisper,
        Kind::Exchange => &mut limits.exchange,
    })
}

/// Shared HTTP client with connection pooling and HTTP/2 reuse across search/fetch requests
/// (avoids re-initializing the Windows TLS certificate store and redoing DNS + TCP + TLS handshakes
/// on every price check).
static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();

fn client() -> Result<&'static reqwest::Client, String> {
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent(concat!("LazyPoe2/", env!("CARGO_PKG_VERSION"), " (github.com/andyanthoine/LazyPoe2)"))
                .tcp_nodelay(true)
                .pool_idle_timeout(Duration::from_secs(90))
                .pool_max_idle_per_host(4)
                .timeout(Duration::from_secs(15))
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Initializes the shared HTTP client (and Windows TLS root store) in the background at startup
/// so the first price check doesn't pay the cold-start cost.
pub fn warm_client() {
    let _ = client();
}

/// Sends one request within the limits, or says how long to wait.
async fn send(kind: Kind, request: reqwest::RequestBuilder) -> Result<Value, String> {
    if let Some(secs) = with_limiter(kind, |l| l.wait(Instant::now())) {
        return Err(format!("wait:{secs}"));
    }
    with_limiter(kind, |l| l.sent.push_back(Instant::now()));
    let response = request.send().await.map_err(|e| e.to_string())?;
    let now = Instant::now();
    with_limiter(kind, |l| l.learn(response.headers(), now));
    let status = response.status();
    if status.as_u16() == 429 {
        let secs = response.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(60);
        with_limiter(kind, |l| l.blocked_until = Some(now + Duration::from_secs(secs)));
        return Err(format!("wait:{secs}"));
    }
    let body = response.bytes().await.map_err(|e| e.to_string())?;
    let json: Value = serde_json::from_slice(&body).map_err(|_| format!("the trade site answered {status}"))?;
    if !status.is_success() {
        let message = json["error"]["message"].as_str().unwrap_or("error");
        return Err(format!("the trade site answered {status}: {message}"));
    }
    Ok(json)
}

/// Searches the trade site: { id, total, result: [listing ids, cheapest first] }.
/// Authenticated when the user saved their trade-site login, so the site applies account rate
/// limits instead of the stricter unauthenticated IP limits.
#[tauri::command]
pub async fn trade_search(app: AppHandle, league: String, query: Value) -> Result<Value, String> {
    let url = format!("{API}/search/poe2/{}", urlencode(&league));
    crate::debug::line(format!("[trade] search in {league}"));
    let request = client()?.post(url).header("Content-Type", "application/json").body(query.to_string());
    let result = send(Kind::Search, with_login(&app, request)).await?;
    crate::debug::line(format!("[trade] {} results", result["total"]));
    Ok(result)
}

/// The sellers of a currency-like item on the trade site's exchange (cheapest first, up to 100,
/// with their offers): { total, result: { id: listing } }. With the user's login, the Instant
/// Buyout ones may carry a hideout ticket.
#[tauri::command]
pub async fn trade_exchange(app: AppHandle, league: String, query: Value) -> Result<Value, String> {
    let url = format!("{API}/exchange/poe2/{}", urlencode(&league));
    crate::debug::line(format!("[trade] exchange in {league}"));
    let request = client()?.post(url).header("Content-Type", "application/json").body(query.to_string());
    let result = send(Kind::Exchange, with_login(&app, request)).await?;
    crate::debug::line(format!("[trade] {} exchange offers", result["total"]));
    Ok(result)
}

/// The listings (price, seller, item) of up to 10 ids of a search.
#[tauri::command]
pub async fn trade_fetch(app: AppHandle, search_id: String, ids: Vec<String>) -> Result<Value, String> {
    if ids.is_empty() || ids.len() > FETCH_MAX || !ids.iter().chain([&search_id]).all(|s| s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')) {
        return Err("bad listing ids".into());
    }
    let url = format!("{API}/fetch/{}?query={search_id}", ids.join(","));
    Ok(send(Kind::Fetch, with_login(&app, client()?.get(url))).await?["result"].take())
}

/// Adds the user's login, if they gave one: the listings then carry their hideout ticket.
fn with_login(app: &AppHandle, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    match crate::trade_session::get(app) {
        Some(id) => request.header("Cookie", format!("POESESSID={id}")),
        None => request,
    }
}

/// Travel to the seller's hideout: what the trade site's button sends, with the listing's ticket.
#[tauri::command]
pub async fn trade_travel(app: AppHandle, token: String) -> Result<(), String> {
    if crate::trade_session::get(&app).is_none() {
        return Err("No trade-site login: add it in Options → Price check.".into());
    }
    crate::debug::line("[trade] travel to hideout requested");
    let request = client()?
        .post(format!("{API}/whisper"))
        .header("Content-Type", "application/json")
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Origin", "https://www.pathofexile.com")
        .header("Referer", "https://www.pathofexile.com/trade2")
        .body(json!({ "token": token }).to_string());
    let answer = send(Kind::Whisper, with_login(&app, request)).await.map_err(|e| {
        crate::debug::line(format!("[trade] travel failed: {e}"));
        e
    })?;
    if answer["success"].as_bool() == Some(false) {
        return Err("the trade site refused (logged out, or the item is gone?)".into());
    }
    Ok(())
}

/// The account name for an explicit POESESSID ("Name#1234"), or None if not logged in.
pub async fn account_name_for_session(session_id: &str) -> Option<String> {
    let request = client()
        .ok()?
        .get("https://www.pathofexile.com/character-window/get-account-name")
        .header("Cookie", format!("POESESSID={session_id}"));
    let answer: Value = serde_json::from_slice(&request.send().await.ok()?.bytes().await.ok()?).ok()?;
    let name = answer["accountName"].as_str()?.to_string();
    crate::debug::line("[trade] login checked: account found");
    Some(name)
}

/// The account name of the login ("Name#1234"), to hide the user's own listings. None if the
/// site doesn't say (the user can type it in the options).
pub async fn account_name(app: &AppHandle) -> Option<String> {
    let session_id = crate::trade_session::get(app)?;
    account_name_for_session(&session_id).await
}

fn urlencode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_before_the_limit() {
        let now = Instant::now();
        let mut limiter = Limiter::new(&[(3, 10)]);
        assert_eq!(limiter.wait(now), None);
        limiter.sent.push_back(now);
        assert_eq!(limiter.wait(now), None);
        limiter.sent.push_back(now);
        // 2 sent of 3: the margin keeps the third for the user's own use of the site.
        assert_eq!(limiter.wait(now + Duration::from_secs(1)), Some(10));
        assert_eq!(limiter.wait(now + Duration::from_secs(11)), None);
    }

    #[test]
    fn encodes_the_league() {
        assert_eq!(urlencode("Conquerors of Wraeclast"), "Conquerors%20of%20Wraeclast");
    }

    #[test]
    fn learns_account_and_ip_rate_limit_headers() {
        let now = Instant::now();
        let mut limiter = Limiter::new(&[(5, 10)]);
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("x-rate-limit-rules", "Account, Ip".parse().unwrap());
        headers.insert("x-rate-limit-account", "10:10:60,25:60:300".parse().unwrap());
        headers.insert("x-rate-limit-account-state", "1:10:0,2:60:0".parse().unwrap());
        headers.insert("x-rate-limit-ip", "8:10:60".parse().unwrap());
        headers.insert("x-rate-limit-ip-state", "1:10:0".parse().unwrap());
        limiter.learn(&headers, now);
        assert_eq!(limiter.rules.len(), 3);
        assert_eq!(limiter.rules[0].max, 10);
        assert_eq!(limiter.rules[1].max, 25);
        assert_eq!(limiter.rules[2].max, 8);
        assert_eq!(limiter.wait(now), None);

        // Restricted state sets blocked_until.
        headers.insert("x-rate-limit-account-state", "10:10:15,10:60:0".parse().unwrap());
        limiter.learn(&headers, now);
        assert_eq!(limiter.wait(now), Some(16));
    }

    #[test]
    fn reset_limits_clears_cached_state() {
        with_limiter(Kind::Search, |l| l.blocked_until = Some(Instant::now() + Duration::from_secs(60)));
        assert!(with_limiter(Kind::Search, |l| l.wait(Instant::now())).is_some());
        reset_limits();
        assert_eq!(with_limiter(Kind::Search, |l| l.wait(Instant::now())), None);
    }
}
