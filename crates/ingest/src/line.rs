//! What the live links to recorders have in common.

use anyhow::{Context, Result, anyhow};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const CONNECT_LIMIT: Duration = Duration::from_secs(20);
const MOST_BYTES: usize = 256 << 20;

/// "10.0.0.5:3000", "http://pc:3000/", "wss://host/api/ws" to the web address without a slash at the end.
pub(crate) fn base_url(typed: &str, name: &str, example: &str) -> Result<reqwest::Url> {
    let mut t = typed.trim().trim_end_matches('/');
    for end in ["/ws", "/api/v1", "/api"] {
        t = t.strip_suffix(end).unwrap_or(t).trim_end_matches('/');
    }
    let t = match t.split_once("://") {
        Some(("ws", rest)) => format!("http://{rest}"),
        Some(("wss", rest)) => format!("https://{rest}"),
        Some(_) => t.to_string(),
        None => format!("http://{t}"),
    };
    reqwest::Url::parse(&t).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        .with_context(|| format!("The {name} address isn't valid. It should look like {example}"))
}

pub(crate) async fn connect(base: &str, path: &str, token: &str, name: &str) -> Result<WebSocketStream<MaybeTlsStream<TcpStream>>> {
    let mut request = format!("{}{path}", base.replacen("http", "ws", 1)).into_client_request()?;
    if !token.is_empty() {
        let value = format!("Bearer {token}").parse().map_err(|_| anyhow!("The token contains characters it can't have"))?;
        request.headers_mut().insert("Authorization", value);
    }
    let limits = WebSocketConfig::default().max_message_size(Some(MOST_BYTES)).max_frame_size(Some(MOST_BYTES));
    let connecting = tokio_tungstenite::connect_async_with_config(request, Some(limits), true);
    let (socket, _) = tokio::time::timeout(CONNECT_LIMIT, connecting).await.map_err(|_| anyhow!("{name} didn't answer"))?.map_err(|e| explain(e, name))?;
    Ok(socket)
}

pub(crate) fn explain(e: tungstenite::Error, name: &str) -> anyhow::Error {
    match e {
        tungstenite::Error::Http(r) if matches!(r.status().as_u16(), 401 | 403) => anyhow!("{name} wants a token. Create one in its settings and enter it here"),
        tungstenite::Error::Http(r) => anyhow!("This address answered {} instead of {name}. Check the address and port", r.status()),
        tungstenite::Error::Io(e) => anyhow!("Couldn't reach {name} ({e}). Check that it is running and the address is right"),
        other => anyhow!("The link to {name} failed: {other}"),
    }
}

/// Live sound of one call. Each call needs a decoder of its own.
pub(crate) struct Ear(opus2::Decoder);
impl Ear {
    pub(crate) fn new() -> Option<Self> {
        opus2::Decoder::new(sm_core::air::VOICE_RATE, opus2::Channels::Mono).inspect_err(|e| tracing::warn!("Live audio can't be decoded: {e}")).ok().map(Self)
    }
    /// Adds what the packet holds. A damaged one is left out.
    pub(crate) fn hear(&mut self, packet: &[u8], out: &mut Vec<i16>) {
        /// The longest a packet can be, 120 ms.
        const MOST: usize = 960;
        let mut samples = [0i16; MOST];
        if let Ok(n) = self.0.decode(packet, &mut samples, false) {
            out.extend_from_slice(&samples[..n]);
        }
    }
}
