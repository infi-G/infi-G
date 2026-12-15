//! Manual YouTube OAuth login (Desktop-app loopback flow, B5.3).
//!
//! ```bash
//! set INFI_G_GOOGLE_CLIENT_ID=...apps.googleusercontent.com
//! set INFI_G_GOOGLE_CLIENT_SECRET=...
//! cargo run --example youtube_login
//! ```
//!
//! Opens nothing by itself: it prints the Google consent URL for you
//! to open, waits on 127.0.0.1 for the redirect, exchanges the code,
//! and prints the tokens to **stdout only**. Nothing is written to
//! disk or logged by us; treat the printed tokens like passwords
//! (use the access token as `ImportCredentials.secret` for the
//! YTM library import; keep the refresh token private — it mints
//! new access tokens).

use infi_g_core::library::google::{
    authorization_url, GoogleOAuthClient, GoogleOAuthConfig, LoopbackListener,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(config) = GoogleOAuthConfig::from_env() else {
        eprintln!("Set INFI_G_GOOGLE_CLIENT_ID and INFI_G_GOOGLE_CLIENT_SECRET first.");
        eprintln!("In Google Cloud Console: APIs & Services > Credentials >");
        eprintln!("Create Credentials > OAuth client ID > Application type: Desktop app.");
        return Ok(());
    };
    let listener = LoopbackListener::bind()?;
    let redirect_uri = listener.redirect_uri();
    let state = format!(
        "{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    println!("Open this URL, sign in, and approve YouTube read-only access:\n");
    println!("{}", authorization_url(&config, &redirect_uri, &state));
    println!("\nWaiting for the browser redirect on {redirect_uri} ...");

    let (code, redirect_uri) = listener.wait_for_code().await?;
    let client = GoogleOAuthClient::new(config);
    let tokens = client.exchange_code(&code, &redirect_uri).await?;
    println!("\nACCESS_TOKEN={}", tokens.access_token);
    if let Some(refresh) = &tokens.refresh_token {
        println!("REFRESH_TOKEN={refresh}");
    }
    println!("expires_in={:?}", tokens.expires_in);
    println!("\nUse the access token as the import secret (never commit it).");
    Ok(())
}
