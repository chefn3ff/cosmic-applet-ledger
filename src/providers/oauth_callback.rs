// SPDX-License-Identifier: MPL-2.0

//! Shared pieces of the local OAuth callback listeners (Codex, Gemini,
//! Antigravity, Grok): a bounded request read and an overall deadline, so a
//! silent or stray local connection can never block or end a sign-in.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;

/// How long a sign-in waits for the browser to come back.
pub const LISTEN_DEADLINE: Duration = Duration::from_secs(300);
/// How long one connection may take to send its request line and headers.
pub const READ_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_REQUEST_BYTES: usize = 8192;

/// How many fresh ports to try when another process already holds `::1` on
/// the port the OS picked for `127.0.0.1`.
const PORT_ATTEMPTS: usize = 8;

/// A callback listener on one port of both loopback addresses. The redirect
/// URIs say `localhost`, which the browser may resolve to `::1` or
/// `127.0.0.1`; holding both means no other local process can take the
/// other one and receive the sign-in code.
pub struct LoopbackListener {
    v4: TcpListener,
    v6: Option<TcpListener>,
}

impl LoopbackListener {
    pub fn port(&self) -> std::io::Result<u16> {
        Ok(self.v4.local_addr()?.port())
    }
}

/// Binds `port` (0 lets the OS pick) on `127.0.0.1` and the same port on
/// `::1`. A machine with no IPv6 loopback gets a v4-only listener (nothing
/// can listen on `::1` there either). If `::1` is taken on a picked port,
/// another port is tried; on a fixed port that is an error.
pub async fn bind_loopback(port: u16) -> std::io::Result<LoopbackListener> {
    let attempts = if port == 0 { PORT_ATTEMPTS } else { 1 };
    let mut last_error = None;
    for _ in 0..attempts {
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
        let bound = v4.local_addr()?.port();
        match bind_v6(bound).await {
            Ok(v6) => return Ok(LoopbackListener { v4, v6 }),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.expect("at least one attempt"))
}

async fn bind_v6(port: u16) -> std::io::Result<Option<TcpListener>> {
    match TcpListener::bind((Ipv6Addr::LOCALHOST, port)).await {
        Ok(listener) => Ok(Some(listener)),
        Err(error) if no_ipv6(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The errors a machine without an IPv6 loopback gives for `::1`.
fn no_ipv6(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::AddrNotAvailable | ErrorKind::Unsupported
    ) || matches!(
        error.raw_os_error(),
        Some(libc::EADDRNOTAVAIL | libc::EAFNOSUPPORT)
    )
}

pub fn deadline() -> Instant {
    Instant::now() + LISTEN_DEADLINE
}

/// Waits for the next connection until `deadline`, then gives up with a
/// "sign-in timed out" error.
pub async fn accept_until(
    listener: &LoopbackListener,
    deadline: Instant,
    provider: &str,
) -> Result<TcpStream, String> {
    let accept = async {
        match &listener.v6 {
            Some(v6) => tokio::select! {
                accepted = listener.v4.accept() => accepted,
                accepted = v6.accept() => accepted,
            },
            None => listener.v4.accept().await,
        }
    };
    match tokio::time::timeout_at(deadline, accept).await {
        Ok(Ok((stream, _))) => Ok(stream),
        Ok(Err(error)) => Err(format!(
            "failed to receive {provider} OAuth callback: {error}"
        )),
        Err(_) => Err(format!(
            "{provider} sign-in timed out after {} minutes",
            LISTEN_DEADLINE.as_secs() / 60
        )),
    }
}

/// Reads one HTTP request up to the end of its headers, at most 8 KiB, within
/// `READ_TIMEOUT`. A connection that is silent, slow, closed or broken yields
/// an empty request, which the caller answers as a bad request and skips, so
/// the listener keeps waiting for the real callback.
pub async fn read_http_request(stream: &mut TcpStream) -> String {
    read_http_request_within(stream, READ_TIMEOUT).await
}

async fn read_http_request_within(stream: &mut TcpStream, limit: Duration) -> String {
    let mut buffer = Vec::with_capacity(1024);
    let read = tokio::time::timeout(limit, async {
        let mut chunk = [0u8; 1024];
        loop {
            let bytes = stream.read(&mut chunk).await?;
            if bytes == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..bytes]);
            if buffer.len() >= MAX_REQUEST_BYTES || buffer.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        Ok::<(), std::io::Error>(())
    })
    .await;
    match read {
        Ok(Ok(())) => String::from_utf8_lossy(&buffer).into_owned(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    async fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let client = TcpStream::connect(addr).await.unwrap();
        let (server, _) = listener.accept().await.unwrap();
        (client, server)
    }

    #[tokio::test]
    async fn reads_a_request_split_across_segments() {
        let (mut client, mut server) = pair().await;
        client.write_all(b"GET /callback?code=1").await.unwrap();
        client.flush().await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        client
            .write_all(b"&state=s HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        let request = read_http_request(&mut server).await;
        assert!(request.starts_with("GET /callback?code=1&state=s HTTP/1.1"));
    }

    #[tokio::test]
    async fn a_silent_connection_times_out_instead_of_blocking() {
        let (_client, mut server) = pair().await;
        let request = read_http_request_within(&mut server, Duration::from_millis(50)).await;
        assert!(request.is_empty());
    }

    #[tokio::test]
    async fn the_callback_port_is_held_on_both_loopback_addresses() {
        let listener = bind_loopback(0).await.unwrap();
        if listener.v6.is_none() {
            eprintln!("skipped: this machine has no IPv6 loopback");
            return;
        }
        let port = listener.port().unwrap();
        let squat = TcpListener::bind((Ipv6Addr::LOCALHOST, port)).await;
        assert_eq!(
            squat.map(|_| ()).unwrap_err().kind(),
            ErrorKind::AddrInUse,
            "another process could take [::1]:{port}"
        );
    }

    #[tokio::test]
    async fn the_callback_is_accepted_on_either_loopback_address() {
        let listener = bind_loopback(0).await.unwrap();
        if listener.v6.is_none() {
            eprintln!("skipped: this machine has no IPv6 loopback");
            return;
        }
        let port = listener.port().unwrap();
        let soon = || Instant::now() + Duration::from_secs(2);
        for host in ["127.0.0.1", "::1"] {
            let _client = TcpStream::connect((host, port)).await.unwrap();
            let accepted = accept_until(&listener, soon(), "Test").await.unwrap();
            assert_eq!(
                accepted.local_addr().unwrap().ip().to_string(),
                host,
                "callback on {host} was not accepted"
            );
        }
    }

    #[tokio::test]
    async fn a_fixed_port_with_ipv6_taken_is_an_error() {
        let Ok(squat) = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).await else {
            eprintln!("skipped: this machine has no IPv6 loopback");
            return;
        };
        let port = squat.local_addr().unwrap().port();
        assert!(bind_loopback(port).await.is_err());
    }

    #[test]
    fn missing_ipv6_counts_as_v4_only() {
        for raw in [libc::EADDRNOTAVAIL, libc::EAFNOSUPPORT] {
            assert!(no_ipv6(&std::io::Error::from_raw_os_error(raw)));
        }
        assert!(!no_ipv6(&std::io::Error::from_raw_os_error(
            libc::EADDRINUSE
        )));
    }

    #[tokio::test]
    async fn waiting_for_the_browser_has_an_overall_deadline() {
        let listener = bind_loopback(0).await.unwrap();
        let soon = Instant::now() + Duration::from_millis(50);
        let error = accept_until(&listener, soon, "Test").await.unwrap_err();
        assert!(error.contains("timed out"));
    }
}
