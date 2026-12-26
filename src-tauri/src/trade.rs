//! Price check results from the official trade site (search, then fetch the cheapest listings), at
//! the addresses its own pages use: they aren't in GGG's list of documented APIs.
//! Called from here and not from the webview, which the trade site doesn't
//! allow (no CORS). Only on the user's request (opening the price check, or its Search button),
//! two requests a check, within the limits the trade site sends back in its headers.
//!
//! Travel to a seller's hideout (opt-in, trade_session.rs): once turned on, with the user's login,
//! listings come with a ticket, and one click sends one ticket, as the trade site's button does.
//! Nothing else sends it: no timer, no retry, no queue, no second one while the first is answered.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::AppHandle;
use tauri_plugin_http::reqwest;
use tauri_plugin_http::reqwest::header::{COOKIE, HeaderValue};

use crate::trade_session;

const API: &str = "https://www.pathofexile.com/api/trade2";
/// Listings fetched in one request (the API's maximum).
const FETCH_MAX: usize = 10;

/// One limit: at most `max` requests in `period`.
#[derive(Clone, Copy)]
struct Rule {
    max: usize,
    period: Duration,
    /// Server-reported hit count at `observed_at`, plus local requests sent since.
    observed_hits: usize,
    observed_at: Option<Instant>,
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
            rules: rules
                .iter()
                .map(|&(max, secs)| Rule { max, period: Duration::from_secs(secs), observed_hits: 0, observed_at: None })
                .collect(),
            sent: VecDeque::new(),
            blocked_until: None,
        }
    }

    /// Extends the block to at least `now + secs`, never shortening an existing longer restriction.
    fn block_for(&mut self, now: Instant, secs: u64) -> u64 {
        let until = now.checked_add(Duration::from_secs(secs)).unwrap_or_else(|| now + Duration::from_secs(86_400));
        let until = self.blocked_until.map_or(until, |cur| cur.max(until));
        self.blocked_until = Some(until);
        until.saturating_duration_since(now).as_secs()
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
        let mut wait = None;
        for rule in &mut self.rules {
            let limit = rule.max.max(2);
            let mut recent = self.sent.iter().copied().filter(|&t| now.duration_since(t) < rule.period);
            if let Some(oldest) = recent.next() {
                let count = 1 + recent.count();
                // One request of margin: other tools of the user (the trade site itself) count too.
                if count + 1 >= limit {
                    let secs = (rule.period - now.duration_since(oldest)).as_secs() + 1;
                    wait = wait.max(Some(secs));
                }
            }
            if let Some(at) = rule.observed_at {
                let elapsed = now.duration_since(at);
                if elapsed < rule.period {
                    if rule.observed_hits.saturating_add(1) >= limit {
                        let secs = (rule.period - elapsed).as_secs() + 1;
                        wait = wait.max(Some(secs));
                    }
                } else {
                    rule.observed_at = None;
                    rule.observed_hits = 0;
                }
            }
        }
        wait
    }

    /// Reserves a request slot if allowed at `now`, or returns seconds to wait.
    fn acquire(&mut self, now: Instant) -> Result<(), u64> {
        if let Some(secs) = self.wait(now) {
            return Err(secs);
        }
        self.sent.push_back(now);
        for rule in &mut self.rules {
            if rule.observed_at.is_some() {
                rule.observed_hits = rule.observed_hits.saturating_add(1);
            }
        }
        Ok(())
    }

    /// Reads the limits from a response: "X-Rate-Limit-Ip: 5:10:60,15:60:300" (max:period:penalty).
    fn learn(&mut self, headers: &reqwest::header::HeaderMap, now: Instant) {
        let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
        let Some(policies) = text("x-rate-limit-rules") else { return };
        let mut rules = Vec::new();
        for policy in policies.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let parse = |s: String| -> Vec<Vec<u64>> {
                s.split(',').map(|r| r.split(':').filter_map(|n| n.trim().parse().ok()).collect()).collect()
            };
            let key = policy.to_ascii_lowercase();
            let limits = text(&format!("x-rate-limit-{key}")).map(parse).unwrap_or_default();
            let states = text(&format!("x-rate-limit-{key}-state")).map(parse).unwrap_or_default();
            for (i, limit) in limits.iter().enumerate() {
                let [max, period, ..] = limit[..] else { continue };
                // Server state: hits:period:restricted.
                let (observed_hits, observed_at) = match states.get(i).map(Vec::as_slice) {
                    Some(&[hits, _, restricted, ..]) => {
                        if restricted > 0 {
                            self.block_for(now, restricted);
                        }
                        let hits = usize::try_from(hits).unwrap_or(usize::MAX);
                        (hits, (hits > 0).then_some(now))
                    }
                    _ => (0, None),
                };
                rules.push(Rule {
                    max: usize::try_from(max).unwrap_or(usize::MAX),
                    period: Duration::from_secs(period),
                    observed_hits,
                    observed_at,
                });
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
    exchange: Limiter,
    travel: Limiter,
}

/// The kinds of request, each with its own limits on the trade site.
#[derive(Clone, Copy)]
enum Kind {
    Search,
    Fetch,
    Exchange,
    Travel,
}

static LIMITS: Mutex<Option<Limits>> = Mutex::new(None);

fn with_limiter<T>(kind: Kind, f: impl FnOnce(&mut Limiter) -> T) -> T {
    let mut limits = LIMITS.lock().unwrap_or_else(|e| e.into_inner());
    // Until the site tells its own: about what it allows today, on the safe side.
    let limits = limits.get_or_insert_with(|| Limits {
        search: Limiter::new(&[(5, 10), (15, 60), (30, 300)]),
        fetch: Limiter::new(&[(12, 4), (16, 12)]),
        exchange: Limiter::new(&[(5, 15), (10, 90), (30, 300)]),
        travel: Limiter::new(&[(10, 10)]),
    });
    f(match kind {
        Kind::Search => &mut limits.search,
        Kind::Fetch => &mut limits.fetch,
        Kind::Exchange => &mut limits.exchange,
        Kind::Travel => &mut limits.travel,
    })
}

/// How LazyPoe2 identifies itself to pathofexile.com (the data scripts: scripts/user-agent.mjs).
///
/// GGG's rule (https://www.pathofexile.com/developer/docs, "User Agent") asks for
/// `OAuth {$clientId}/{$version} (contact: {$contact}) ...`. The `OAuth {$clientId}` part can't be met:
/// LazyPoe2 has no client id, as GGG doesn't take new applications at the moment, and a made-up one
/// would be false. If GGG registers the app, the format must become `OAuth {clientId}/…`.
const USER_AGENT: &str = concat!("LazyPoe2/", env!("CARGO_PKG_VERSION"), " (contact: https://github.com/andyanthoine/LazyPoe2)");

static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
static LOGIN_CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();

fn builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(15))
        .cookie_store(false)
}

fn client() -> Result<reqwest::Client, String> {
    CLIENT.get_or_init(|| builder().build().map_err(|e| e.to_string())).clone()
}

/// For the requests that carry the login: HTTPS only, never followed to another address, sent once.
fn login_client() -> Result<reqwest::Client, String> {
    LOGIN_CLIENT
        .get_or_init(|| {
            builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .build()
                .map_err(|e| e.to_string())
        })
        .clone()
}

/// Adds the login to a request to www.pathofexile.com, and refuses any other address.
fn with_login(request: reqwest::RequestBuilder, login: &str) -> Result<reqwest::RequestBuilder, String> {
    let to_the_site = request
        .try_clone()
        .and_then(|r| r.build().ok())
        .is_some_and(|r| r.url().scheme() == "https" && r.url().host_str() == Some("www.pathofexile.com") && r.url().port().is_none() && r.url().path().starts_with("/api/trade2/"));
    if !to_the_site {
        return Err("the login is only for www.pathofexile.com".into());
    }
    let mut cookie = HeaderValue::from_str(&format!("POESESSID={login}")).map_err(|_| "the saved login can't be used".to_string())?;
    // Left out of what the HTTP library prints.
    cookie.set_sensitive(true);
    Ok(request.header(COOKIE, cookie))
}

/// Sends one request within the limits, or says how long to wait.
async fn send(kind: Kind, request: reqwest::RequestBuilder) -> Result<Value, String> {
    let (status, body) = ask(kind, request).await?;
    read(status, &body)
}

/// A search's listings or offers: with the login when travel is on, so that they carry their ticket.
async fn send_for_listings(app: &AppHandle, kind: Kind, request: impl Fn(reqwest::Client) -> reqwest::RequestBuilder) -> Result<Value, String> {
    let Some(login) = trade_session::usable(app) else { return send(kind, request(client()?)).await };
    let (status, body) = ask(kind, with_login(request(login_client()?), &login.id)?).await?;
    if is_refusal(status) {
        trade_session::refused(app, login.generation);
    }
    read(status, &body)
}

fn is_refusal(status: reqwest::StatusCode) -> bool {
    matches!(status.as_u16(), 401 | 403)
}

fn read(status: reqwest::StatusCode, body: &[u8]) -> Result<Value, String> {
    let json: Value = serde_json::from_slice(body).map_err(|_| format!("the trade site answered {status}"))?;
    if !status.is_success() {
        let message = json["error"]["message"].as_str().unwrap_or("error");
        return Err(format!("the trade site answered {status}: {message}"));
    }
    Ok(json)
}

async fn ask(kind: Kind, request: reqwest::RequestBuilder) -> Result<(reqwest::StatusCode, Vec<u8>), String> {
    with_limiter(kind, |l| l.acquire(Instant::now())).map_err(|secs| format!("wait:{secs}"))?;
    let response = request.send().await.map_err(|e| e.to_string())?;
    let status = response.status();
    let now = Instant::now();
    if status.as_u16() == 429 {
        let retry_after = response.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(60);
        let wait = with_limiter(kind, |l| {
            l.learn(response.headers(), now);
            l.block_for(now, retry_after)
        });
        return Err(format!("wait:{wait}"));
    }
    with_limiter(kind, |l| l.learn(response.headers(), now));
    Ok((status, response.bytes().await.map_err(|e| e.to_string())?.to_vec()))
}

fn valid_league(league: &str) -> bool {
    let trimmed = league.trim();
    !trimmed.is_empty() && !matches!(trimmed, "." | "..")
}

fn valid_fetch_ids(search_id: &str, ids: &[String]) -> bool {
    let valid = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    !ids.is_empty() && ids.len() <= FETCH_MAX && valid(search_id) && ids.iter().all(|s| valid(s))
}

/// Searches the trade site: { id, total, result: [listing ids, cheapest first] }.
#[tauri::command]
pub async fn trade_search(league: String, query: Value) -> Result<Value, String> {
    if !valid_league(&league) {
        return Err("bad league".into());
    }
    let url = format!("{API}/search/poe2/{}", urlencode(&league));
    crate::debug::line(format!("[trade] search in {league}"));
    let result = send(Kind::Search, client()?.post(url).header("Content-Type", "application/json").body(query.to_string())).await?;
    crate::debug::line(format!("[trade] {} results", result["total"]));
    Ok(result)
}

/// The sellers of a currency-like item on the trade site's exchange (cheapest first, up to 100,
/// with their offers): { total, result: { id: listing } }.
#[tauri::command]
pub async fn trade_exchange(app: AppHandle, league: String, query: Value) -> Result<Value, String> {
    if !valid_league(&league) {
        return Err("bad league".into());
    }
    let url = format!("{API}/exchange/poe2/{}", urlencode(&league));
    crate::debug::line(format!("[trade] exchange in {league}"));
    let request = |client: reqwest::Client| client.post(&url).header("Content-Type", "application/json").body(query.to_string());
    let result = send_for_listings(&app, Kind::Exchange, request).await?;
    crate::debug::line(format!("[trade] {} exchange offers", result["total"]));
    Ok(result)
}

/// The listings (price, seller, item) of up to 10 ids of a search.
#[tauri::command]
pub async fn trade_fetch(app: AppHandle, search_id: String, ids: Vec<String>) -> Result<Value, String> {
    if !valid_fetch_ids(&search_id, &ids) {
        return Err("bad listing ids".into());
    }
    let url = format!("{API}/fetch/{}?query={search_id}", ids.join(","));
    Ok(send_for_listings(&app, Kind::Fetch, |client| client.get(&url)).await?["result"].take())
}

/// A travel request is waiting for its answer.
static TRAVELLING: AtomicBool = AtomicBool::new(false);

/// The one travel request allowed at a time, until dropped.
struct OneTravel<'a>(&'a AtomicBool);

impl<'a> OneTravel<'a> {
    fn begin(flag: &'a AtomicBool) -> Result<Self, String> {
        if flag.swap(true, Ordering::SeqCst) { Err(IN_PROGRESS.into()) } else { Ok(Self(flag)) }
    }
}

impl Drop for OneTravel<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

const IN_PROGRESS: &str = "A travel is already waiting for its answer: this click sent nothing.";
const NO_LOGIN: &str = "Travel to hideout is off, or no login is saved: see Options → Price check.";
const NO_TICKET: &str = "This offer has no travel ticket: open it on the trade site.";
const NO_ANSWER: &str = "No answer from the trade site. The travel may still have started: look at the game before you click again.";
const NOT_ACCEPTED: &str = "The trade site didn't accept this travel: the item may be sold. Nothing was sent again.";

/// The request the trade site's own button sends, with the listing's ticket.
fn travel_request(client: &reqwest::Client, login: &str, ticket: &str) -> Result<reqwest::RequestBuilder, String> {
    let request = client
        .post(format!("{API}/whisper"))
        .header("Content-Type", "application/json")
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Origin", "https://www.pathofexile.com")
        .header("Referer", "https://www.pathofexile.com/trade2")
        .body(json!({ "token": ticket }).to_string());
    with_login(request, login)
}

/// What the site's answer means, in fixed texts: its own isn't shown.
fn travel_answer(status: reqwest::StatusCode, body: &[u8]) -> Result<(), String> {
    if is_refusal(status) {
        return Err(trade_session::REFUSED.into());
    }
    let accepted = status.is_success() && serde_json::from_slice::<Value>(body).is_ok_and(|answer| answer["success"].as_bool() != Some(false) && answer["error"].is_null());
    if accepted { Ok(()) } else { Err(NOT_ACCEPTED.into()) }
}

/// Travel to the seller's hideout: one click of the user, one request.
#[tauri::command]
pub async fn trade_travel(app: AppHandle, token: String) -> Result<(), String> {
    let _one = OneTravel::begin(&TRAVELLING)?;
    if trade_session::is_refused() {
        return Err(trade_session::REFUSED.into());
    }
    let login = trade_session::usable(&app).ok_or(NO_LOGIN)?;
    if token.is_empty() {
        return Err(NO_TICKET.into());
    }
    match ask(Kind::Travel, travel_request(&login_client()?, &login.id, &token)?).await {
        Ok((status, body)) => {
            crate::debug::line(format!("[trade] travel to hideout: the site answered {}", status.as_u16()));
            if is_refusal(status) {
                trade_session::refused(&app, login.generation);
            }
            travel_answer(status, &body)
        }
        Err(e) if e.starts_with("wait:") => Err(e),
        Err(_) => {
            crate::debug::line("[trade] travel to hideout: no answer");
            Err(NO_ANSWER.into())
        }
    }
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

    fn headers(pairs: &[(&str, &str)]) -> reqwest::header::HeaderMap {
        let mut map = reqwest::header::HeaderMap::new();
        for &(name, value) in pairs {
            map.insert(
                reqwest::header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_str(value).unwrap(),
            );
        }
        map
    }

    #[test]
    fn learns_spaced_policies_and_never_shortens_restrictions() {
        let now = Instant::now();
        let mut limiter = Limiter::new(&[(5, 10)]);
        limiter.learn(
            &headers(&[
                ("x-rate-limit-rules", "Account, Ip, "),
                ("x-rate-limit-account", "5:10:60,15:60:300"),
                ("x-rate-limit-account-state", "1:10:0,15:60:300"),
                ("x-rate-limit-ip", "3:10:60"),
                ("x-rate-limit-ip-state", "1:10:45"),
            ]),
            now,
        );
        assert_eq!(limiter.rules.len(), 3);
        // 300 s penalty from Account is kept even though Ip reported a shorter 45 s penalty.
        assert_eq!(limiter.wait(now), Some(301));
        // A 429 default (60 s) never shortens the existing 300 s penalty.
        assert_eq!(limiter.block_for(now, 60), 300);
        assert_eq!(limiter.wait(now), Some(301));
        // A longer penalty extends it.
        assert_eq!(limiter.block_for(now, 600), 600);
        assert_eq!(limiter.wait(now), Some(601));
    }

    #[test]
    fn respects_server_reported_hits_per_window() {
        let now = Instant::now();
        let mut limiter = Limiter::new(&[(5, 10), (15, 60)]);
        limiter.learn(
            &headers(&[
                ("x-rate-limit-rules", "Ip"),
                ("x-rate-limit-ip", "5:10:60,15:60:300"),
                ("x-rate-limit-ip-state", "4:10:0,10:60:0"),
            ]),
            now,
        );
        // Already at 4 of 5 in the 10 s window: holds back to keep the 1-request margin.
        assert_eq!(limiter.acquire(now + Duration::from_secs(1)), Err(10));
        // After 10 s, the short window clears while the 60 s window still remembers 10 of 15.
        let t = now + Duration::from_secs(10);
        for _ in 0..4 {
            assert_eq!(limiter.acquire(t), Ok(()));
        }
        assert_eq!(limiter.acquire(t), Err(51));

        // High hits on the longer window do not falsely block the shorter window.
        let mut multi = Limiter::new(&[(5, 10), (15, 60)]);
        multi.learn(
            &headers(&[
                ("x-rate-limit-rules", "Ip"),
                ("x-rate-limit-ip", "5:10:60,15:60:300"),
                ("x-rate-limit-ip-state", "1:10:0,10:60:0"),
            ]),
            now,
        );
        for _ in 0..3 {
            assert_eq!(multi.acquire(now), Ok(()));
        }
        assert_eq!(multi.acquire(now), Err(11));
    }

    #[test]
    fn acquire_enforces_window_limit_atomically() {
        let now = Instant::now();
        let mut limiter = Limiter::new(&[(3, 10)]);
        assert_eq!(limiter.acquire(now), Ok(()));
        assert_eq!(limiter.acquire(now), Ok(()));
        assert_eq!(limiter.acquire(now + Duration::from_secs(1)), Err(10));
        assert_eq!(limiter.acquire(now + Duration::from_secs(11)), Ok(()));
    }

    #[test]
    fn rejects_empty_fetch_ids_and_bad_leagues() {
        assert!(valid_fetch_ids("search_1", &["abc-123".into()]));
        assert!(!valid_fetch_ids("", &["abc".into()]));
        assert!(!valid_fetch_ids("search_1", &[]));
        assert!(!valid_fetch_ids("search_1", &["".into()]));
        assert!(!valid_fetch_ids("search_1", &["ok".into(), "".into()]));
        let too_many: [String; FETCH_MAX + 1] = std::array::from_fn(|_| "a".into());
        assert!(!valid_fetch_ids("search_1", &too_many));
        assert!(!valid_fetch_ids("../x", &["ok".into()]));

        assert!(valid_league("Standard"));
        assert!(valid_league("Conquerors of Wraeclast"));
        for bad in ["", "   ", ".", "..", " .. "] {
            assert!(!valid_league(bad), "{bad:?}");
            assert_eq!(tauri::async_runtime::block_on(trade_search(bad.into(), json!({}))), Err("bad league".into()));
        }
    }

    const LOGIN: &str = "0123456789abcdef0123456789abcdef";

    /// A site on this PC that gives the same answer to each connection, and how many it got.
    fn fake_site(answer: &'static str) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = count.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                seen.fetch_add(1, Ordering::SeqCst);
                let _ = stream.read(&mut [0; 4096]);
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        (url, count)
    }

    #[test]
    fn one_travel_is_one_request_whatever_the_answer() {
        const END: &str = "Connection: close\r\nContent-Length: 0\r\n\r\n";
        let answers: [(&'static str, Option<u16>); 6] = [
            (concat!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 16\r\n\r\n", r#"{"success":true}"#), Some(200)),
            ("HTTP/1.1 401 Unauthorized\r\n", Some(401)),
            ("HTTP/1.1 403 Forbidden\r\n", Some(403)),
            ("HTTP/1.1 302 Found\r\nLocation: /elsewhere\r\n", Some(302)),
            ("HTTP/1.1 500 Internal Server Error\r\n", Some(500)),
            // Cut without an answer.
            ("", None),
        ];
        // As login_client, but this fake site has no HTTPS.
        let client = builder().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).build().unwrap();
        let ask_once = |answer: &'static str| {
            let (url, count) = fake_site(answer);
            let got = tauri::async_runtime::block_on(ask(Kind::Travel, client.post(&url).body("{}")));
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(count.load(Ordering::SeqCst), 1, "{answer}");
            (url, count, got)
        };
        for (answer, status) in answers {
            let whole = if answer.is_empty() || answer.contains("200 OK") { answer } else { Box::leak(format!("{answer}{END}").into_boxed_str()) };
            assert_eq!(ask_once(whole).2.ok().map(|(s, _)| s.as_u16()), status, "{answer}");
        }
        // 429: then nothing is sent until the time the site gave.
        let (url, count, got) = ask_once(Box::leak(format!("HTTP/1.1 429 Too Many Requests\r\nRetry-After: 77\r\n{END}").into_boxed_str()));
        assert_eq!(got.unwrap_err(), "wait:77");
        let again = tauri::async_runtime::block_on(ask(Kind::Travel, client.post(&url).body("{}")));
        assert!(again.unwrap_err().starts_with("wait:"));
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_second_travel_is_refused_while_the_first_waits() {
        let flag = AtomicBool::new(false);
        let first = OneTravel::begin(&flag).unwrap();
        assert_eq!(OneTravel::begin(&flag).err().unwrap(), IN_PROGRESS);
        // The refused one doesn't free the place of the first.
        assert!(OneTravel::begin(&flag).is_err());
        drop(first);
        assert!(OneTravel::begin(&flag).is_ok());
    }

    #[test]
    fn answers_are_told_in_fixed_words() {
        let answer = |status: u16, body: &str| travel_answer(reqwest::StatusCode::from_u16(status).unwrap(), body.as_bytes());
        assert_eq!(answer(200, r#"{"success":true}"#), Ok(()));
        for status in [401, 403] {
            assert_eq!(answer(status, LOGIN), Err(trade_session::REFUSED.into()));
        }
        for (status, body) in [(200, r#"{"success":false}"#), (200, r#"{"error":{"message":"x"}}"#), (200, "<html>"), (302, ""), (400, LOGIN), (404, "{}"), (500, "")] {
            assert_eq!(answer(status, body), Err(NOT_ACCEPTED.into()), "{status} {body}");
        }
    }

    #[test]
    fn the_login_only_goes_to_the_site_over_https() {
        let client = login_client().unwrap();
        for url in [
            "http://www.pathofexile.com/api/trade2/whisper", "https://pathofexile.com/api/trade2/whisper",
            "https://api.pathofexile.com/api/trade2/whisper", "https://www.pathofexile.com.example.org/api/trade2/whisper",
            "https://www.pathofexile.com:8443/api/trade2/whisper", "https://www.pathofexile.com/my-account",
            "https://www.pathofexile.com/api/trade2", "https://www.pathofexile.com/api/trade2/../../my-account",
            "https://www.pathofexile.com/api/trade2evil/whisper", "https://github.com/andyanthoine/LazyPoe2",
            "https://poe.ninja/",
        ] {
            let error = with_login(client.get(url), LOGIN).expect_err(url);
            assert!(!error.contains(LOGIN));
        }
        let request = travel_request(&client, LOGIN, "ticket").unwrap().build().unwrap();
        assert_eq!(request.url().as_str(), "https://www.pathofexile.com/api/trade2/whisper");
        assert_eq!(request.headers()[COOKIE].to_str().unwrap(), format!("POESESSID={LOGIN}"));
        assert_eq!(request.body().unwrap().as_bytes().unwrap(), br#"{"token":"ticket"}"#);
        // Not in what the HTTP library prints of a request.
        assert!(!format!("{request:?}").contains(LOGIN));
        // The client's own name (`identifies_itself`): nothing here takes its place.
        assert!(!request.headers().contains_key("user-agent"));
        assert!(format!("{client:?}").contains(USER_AGENT));
    }

    /// Read from a local server standing for the site: nothing is sent to pathofexile.com.
    #[test]
    fn identifies_itself() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        let received = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let read = stream.read(&mut chunk).unwrap();
                assert!(read > 0, "the request was cut");
                request.extend_from_slice(&chunk[..read]);
            }
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            String::from_utf8(request).unwrap()
        });
        tauri::async_runtime::block_on(async { client().unwrap().get(url).send().await }).unwrap();
        let request = received.join().unwrap();
        let agents: Vec<_> = request.lines().filter_map(|l| l.split_once(": ").filter(|(name, _)| name.eq_ignore_ascii_case("user-agent"))).map(|(_, value)| value).collect();
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(agents, [format!("LazyPoe2/{version} (contact: https://github.com/andyanthoine/LazyPoe2)")]);
        // No registration with GGG to claim, no browser to pretend to be.
        assert!(!agents[0].contains("OAuth") && !agents[0].contains("Mozilla"));
    }

    #[test]
    fn encodes_the_league() {
        assert_eq!(urlencode("Conquerors of Wraeclast"), "Conquerors%20of%20Wraeclast");
    }
}
