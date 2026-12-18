//! Google OAuth loopback flow for YouTube Data API access
//! (B5.3 remainder): a **Desktop app** OAuth client is the correct
//! Google client type for this — loopback redirects
//! (`http://127.0.0.1:<port>/`) are the sanctioned installed-app
//! flow. Credentials come from the environment
//! (`INFI_G_GOOGLE_CLIENT_ID` / `INFI_G_GOOGLE_CLIENT_SECRET`) and
//! are never stored in the repo; minted tokens are handed to the
//! caller (the `youtube_login` example prints them to the user's
//! terminal only) and used per-call by `YtmLibraryImport`.
//!
//! The listener is a std TCP socket on a blocking thread — no new
//! dependency and no tokio `net` feature needed.

use serde::Deserialize;

use crate::error::{AppError, ErrorSource};
use crate::lyrics::providers::http_client;

pub const YOUTUBE_READONLY_SCOPE: &str = "https://www.googleapis.com/auth/youtube.readonly";
const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

/// User-supplied Google OAuth client (Desktop app type).
#[derive(Debug, Clone)]
pub struct GoogleOAuthConfig {
    pub client_id: String,
    pub client_secret: String,
}

impl GoogleOAuthConfig {
    pub fn from_env() -> Option<Self> {
        let client_id = std::env::var("INFI_G_GOOGLE_CLIENT_ID").ok()?;
        let client_secret = std::env::var("INFI_G_GOOGLE_CLIENT_SECRET").ok()?;
        if client_id.trim().is_empty() || client_secret.trim().is_empty() {
            return None;
        }
        Some(Self { client_id, client_secret })
    }
}

/// What Google returns from the token endpoint.
#[derive(Debug, Clone, Deserialize)]
pub struct GoogleTokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<i64>,
}

fn auth_error(detail: &str) -> AppError {
    AppError::auth(
        ErrorSource::Account,
        format!("google oauth: {detail}"),
        crate::error::AuthAction::EnableProxy,
    )
}

/// Build the consent URL the user opens in their browser.
pub fn authorization_url(config: &GoogleOAuthConfig, redirect_uri: &str, state: &str) -> String {
    let mut url = reqwest::Url::parse(AUTH_URL).expect("static auth url");
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("client_id", &config.client_id);
        pairs.append_pair("response_type", "code");
        pairs.append_pair("redirect_uri", redirect_uri);
        pairs.append_pair("scope", YOUTUBE_READONLY_SCOPE);
        pairs.append_pair("access_type", "offline");
        pairs.append_pair("prompt", "consent");
        pairs.append_pair("state", state);
    }
    url.to_string()
}

/// Loopback listener bound on an ephemeral port.
pub struct LoopbackListener {
    listener: std::net::TcpListener,
    port: u16,
}

impl LoopbackListener {
    pub fn bind() -> Result<Self, AppError> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
            .map_err(|error| auth_error(&format!("loopback bind failed: {error}")))?;
        let port = listener
            .local_addr()
            .map_err(|error| auth_error(&format!("loopback addr failed: {error}")))?
            .port();
        Ok(Self { listener, port })
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }

    /// Wait for the browser redirect, answer it, and return
    /// `(code, redirect_uri)`. Runs the blocking accept off-runtime.
    pub async fn wait_for_code(self) -> Result<(String, String), AppError> {
        let redirect_uri = self.redirect_uri();
        let accepted = tokio::task::spawn_blocking(move || {
            let (mut stream, _) = self
                .listener
                .accept()
                .map_err(|error| auth_error(&format!("loopback accept failed: {error}")))?;
            use std::io::{Read, Write};
            let mut buffer = [0u8; 8192];
            let read = stream
                .read(&mut buffer)
                .map_err(|error| auth_error(&format!("loopback read failed: {error}")))?;
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            let outcome = parse_code_from_request(&request);
            let body = "<html><body><h1>Sign-in complete</h1><p>Return to infi-G.</p></body></html>";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
            outcome.ok_or_else(|| auth_error("redirect carried no code"))
        })
        .await
        .map_err(|_| auth_error("loopback task failed"))??;
        Ok((accepted.0, redirect_uri))
    }
}

/// Parse `code` (and optional `state`) out of an HTTP request head.
pub fn parse_code_from_request(request_head: &str) -> Option<(String, Option<String>)> {
    let target = request_head.split_whitespace().nth(1)?;
    let query = target.split('?').nth(1)?;
    let mut code = None;
    let mut state = None;
    for pair in query.split('&') {
        if let Some(value) = pair.strip_prefix("code=") {
            code = Some(percent_decode(value));
        } else if let Some(value) = pair.strip_prefix("state=") {
            state = Some(percent_decode(value));
        }
    }
    code.map(|code| (code, state))
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(if bytes[index] == b'+' { b' ' } else { bytes[index] });
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Google token-endpoint client (base URL overridable for tests).
pub struct GoogleOAuthClient {
    client: reqwest::Client,
    token_url: String,
    config: GoogleOAuthConfig,
}

impl GoogleOAuthClient {
    pub fn new(config: GoogleOAuthConfig) -> Self {
        Self::with_token_url(config, TOKEN_URL.to_owned())
    }

    pub fn with_token_url(config: GoogleOAuthConfig, token_url: String) -> Self {
        Self {
            client: http_client(),
            token_url,
            config,
        }
    }

    /// Exchange an authorization code for tokens.
    pub async fn exchange_code(
        &self,
        code: &str,
        redirect_uri: &str,
    ) -> Result<GoogleTokenResponse, AppError> {
        self.post_token(&[
            ("client_id", self.config.client_id.as_str()),
            ("client_secret", self.config.client_secret.as_str()),
            ("code", code),
            ("grant_type", "authorization_code"),
            ("redirect_uri", redirect_uri),
        ])
        .await
    }

    /// Mint a fresh access token from a refresh token.
    #[allow(dead_code)] // exposed for the upcoming token-refresh facade call
    pub async fn refresh(&self, refresh_token: &str) -> Result<GoogleTokenResponse, AppError> {
        self.post_token(&[
            ("client_id", self.config.client_id.as_str()),
            ("client_secret", self.config.client_secret.as_str()),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
        ])
        .await
    }

    async fn post_token(&self, form: &[(&str, &str)]) -> Result<GoogleTokenResponse, AppError> {
        let response = self
            .client
            .post(&self.token_url)
            .form(form)
            .send()
            .await
            .map_err(|_| auth_error("token request failed"))?;
        if !response.status().is_success() {
            return Err(auth_error(&format!("token http {}", response.status().as_u16())));
        }
        response
            .json()
            .await
            .map_err(|_| auth_error("token response unreadable"))
    }
}


/// One YouTube playlist with its importable items.
#[derive(Debug, Clone)]
pub struct YoutubeLibraryPlaylist {
    pub title: String,
    pub candidates: Vec<crate::library::imports::ImportedCandidate>,
}

async fn get_library_json(
    client: &reqwest::Client,
    url: &str,
    access_token: &str,
) -> Result<serde_json::Value, AppError> {
    let response = client
        .get(url)
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|_| auth_error("youtube library request failed"))?;
    let status = response.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(auth_error(&format!("youtube access denied (http {})", status.as_u16())));
    }
    if !status.is_success() {
        return Err(auth_error(&format!("youtube library http {}", status.as_u16())));
    }
    response
        .json()
        .await
        .map_err(|_| auth_error("youtube library response unreadable"))
}

async fn fetch_playlist_items(
    client: &reqwest::Client,
    access_token: &str,
    playlist_id: &str,
) -> Result<Vec<crate::library::imports::ImportedCandidate>, AppError> {
    let mut out = Vec::new();
    let mut page: Option<String> = None;
    for _ in 0..40 {
        let mut url = format!(
            "https://www.googleapis.com/youtube/v3/playlistItems?part=snippet&maxResults=50&playlistId={playlist_id}"
        );
        if let Some(token) = &page {
            url.push_str("&pageToken=");
            url.push_str(token);
        }
        let value = get_library_json(client, &url, access_token).await?;
        if let Some(items) = value.get("items").and_then(|v| v.as_array()) {
            for item in items {
                let snippet = &item["snippet"];
                let video_id = snippet["resourceId"]["videoId"]
                    .as_str()
                    .or_else(|| snippet["videoId"].as_str())
                    .unwrap_or("");
                let title = snippet["title"].as_str().unwrap_or("").trim();
                if video_id.is_empty() || title.is_empty() || title == "Private video" || title == "Deleted video" {
                    continue;
                }
                let artist = snippet["videoOwnerChannelTitle"]
                    .as_str()
                    .or_else(|| snippet["channelTitle"].as_str())
                    .unwrap_or("YouTube")
                    .trim_end_matches(" - Topic")
                    .to_owned();
                let artwork = ["high", "medium", "default"]
                    .iter()
                    .find_map(|size| snippet["thumbnails"][size]["url"].as_str())
                    .map(str::to_owned);
                out.push(crate::library::imports::ImportedCandidate {
                    source_id: video_id.to_owned(),
                    title: title.to_owned(),
                    artist,
                    album: None,
                    duration_ms: 0,
                    isrc: None,
                    artwork_url: artwork,
                    video_id: Some(video_id.to_owned()),
                });
            }
        }
        page = value.get("nextPageToken").and_then(|v| v.as_str()).map(str::to_owned);
        if page.is_none() {
            break;
        }
    }
    Ok(out)
}

/// List the signed-in user's YouTube playlists and their items using the
/// OAuth access token. Read-only (`youtube.readonly` scope).
pub async fn fetch_library_playlists(
    access_token: &str,
) -> Result<Vec<YoutubeLibraryPlaylist>, AppError> {
    let client = http_client();
    let mut playlists = Vec::new();
    let mut page: Option<String> = None;
    for _ in 0..20 {
        let mut url = "https://www.googleapis.com/youtube/v3/playlists?part=snippet&mine=true&maxResults=50".to_owned();
        if let Some(token) = &page {
            url.push_str("&pageToken=");
            url.push_str(token);
        }
        let value = get_library_json(&client, &url, access_token).await?;
        if let Some(items) = value.get("items").and_then(|v| v.as_array()) {
            for item in items {
                let playlist_id = item["id"].as_str().unwrap_or("");
                if playlist_id.is_empty() {
                    continue;
                }
                let title = item["snippet"]["title"].as_str().unwrap_or("YouTube playlist").to_owned();
                let candidates = fetch_playlist_items(&client, access_token, playlist_id).await?;
                playlists.push(YoutubeLibraryPlaylist { title, candidates });
            }
        }
        page = value.get("nextPageToken").and_then(|v| v.as_str()).map(str::to_owned);
        if page.is_none() {
            break;
        }
    }
    Ok(playlists)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::http::serve_sequence;

    fn config() -> GoogleOAuthConfig {
        GoogleOAuthConfig {
            client_id: "cid.apps.googleusercontent.com".to_owned(),
            client_secret: "test-secret-value".to_owned(),
        }
    }

    #[test]
    fn authorization_url_carries_scope_state_and_redirect() {
        let url = authorization_url(&config(), "http://127.0.0.1:1234/", "xyz");
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"), "{url}");
        assert!(url.contains("response_type=code"), "{url}");
        assert!(url.contains("youtube.readonly"), "{url}");
        assert!(url.contains("state=xyz"), "{url}");
        assert!(url.contains("127.0.0.1%3A1234"), "{url}");
    }

    #[test]
    fn code_parsing_from_request_head() {
        let head = "GET /?state=s1&code=4%2Fabc_def HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
        let (code, state) = parse_code_from_request(head).expect("code");
        assert_eq!(code, "4/abc_def");
        assert_eq!(state.as_deref(), Some("s1"));
        assert!(parse_code_from_request("GET / HTTP/1.1").is_none());
    }

    #[tokio::test]
    async fn exchange_code_posts_and_parses_tokens() {
        let body = br#"{"access_token":"ya29.test","refresh_token":"refresh-1","expires_in":3599}"#;
        let server = serve_sequence(vec![body.to_vec()]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let client = GoogleOAuthClient::with_token_url(config(), format!("{base}/token"));
        let tokens = client
            .exchange_code("the-code", "http://127.0.0.1:9999/")
            .await
            .expect("exchange");
        assert_eq!(tokens.access_token, "ya29.test");
        assert_eq!(tokens.refresh_token.as_deref(), Some("refresh-1"));
        assert_eq!(tokens.expires_in, Some(3599));
        assert_eq!(server.ranges.lock().expect("ranges").len(), 1);
    }

    #[tokio::test]
    async fn loopback_captures_the_redirect_code() {
        let listener = LoopbackListener::bind().expect("bind");
        let redirect = listener.redirect_uri();
        let port = listener.port;
        let waiting = tokio::spawn(async move { listener.wait_for_code().await });
        let url = format!("{redirect}?code=loopback-code&state=s");
        let response = http_client().get(&url).send().await.expect("browser hit");
        assert!(response.status().is_success());
        let (code, uri) = waiting.await.expect("task").expect("code");
        assert_eq!(code, "loopback-code");
        assert_eq!(uri, format!("http://127.0.0.1:{port}/"));
    }
}
