// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Simul8:Mobile
// SPDX-License-Identifier: Apache-2.0

//! The TCP AT bridge listener (COMM-1, `design/sentin8-simul8-simulators-design.md`
//! §2.1).
//!
//! A serial-over-TCP AT bridge (the `tcp_addr` a modem row names) presents a
//! GSM modem's byte stream over a socket. `sentin8:sms`'s `TcpTransport`
//! connects here, so this module is the simulator's protocol listener: it
//! reads lines, drives [`crate::at_bridge::Modem`], and writes the exact
//! replies the modem answers.

use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

use crate::at_bridge::Modem;

/// Spawn the AT bridge listener on `addr` (for example `0.0.0.0:18583`).
///
/// The listener is best-effort: a bind failure is logged and does not stop
/// the HTTP service, because a service whose management surface is up is more
/// useful than one that refuses to start when its listener port is taken.
pub async fn spawn_listener(addr: String, modem: Arc<tokio::sync::Mutex<Modem>>) {
    match TcpListener::bind(&addr).await {
        Ok(listener) => {
            tracing::info!(%addr, "simul8-mobile: AT bridge listening");
            tokio::spawn(async move {
                loop {
                    match listener.accept().await {
                        Ok((stream, peer)) => {
                            let modem = modem.clone();
                            tokio::spawn(async move {
                                if let Err(e) = serve(stream, modem).await {
                                    tracing::warn!(%peer, error = %e, "simul8-mobile: AT session ended");
                                }
                            });
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "simul8-mobile: AT accept error");
                        }
                    }
                }
            });
        }
        Err(e) => {
            tracing::warn!(%addr, error = %e, "simul8-mobile: AT bridge could not bind");
        }
    }
}

/// Serve one modem connection until the host closes it.
///
/// The AT protocol terminates a command with a bare CR (`\r`); a real modem
/// accepts CR or CRLF, so the reader consumes bytes up to either.
async fn serve(
    stream: TcpStream,
    modem: Arc<tokio::sync::Mutex<Modem>>,
) -> std::io::Result<()> {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut command = String::new();

    loop {
        command.clear();
        // Read one command line: bytes up to a bare CR or LF.
        let mut byte = [0u8; 1];
        loop {
            let read = reader.read(&mut byte).await?;
            if read == 0 {
                return Ok(());
            }
            if byte[0] == b'\r' || byte[0] == b'\n' {
                break;
            }
            command.push(byte[0] as char);
        }
        if command.is_empty() {
            continue;
        }

        let result = {
            let mut guard = modem.lock().await;
            guard.handle(&command)
        };
        let awaiting = result.awaiting_pdu;

        write_half.write_all(result.response.as_bytes()).await?;
        write_half.flush().await?;

        if awaiting {
            // The host now sends the hex PDU followed by Ctrl-Z (0x1A).
            let mut payload = Vec::new();
            let mut byte = [0u8; 1];
            loop {
                let read = reader.read(&mut byte).await?;
                if read == 0 {
                    return Ok(());
                }
                if byte[0] == 0x1A || byte[0] == b'\r' || byte[0] == b'\n' {
                    break;
                }
                payload.push(byte[0]);
            }
            let pdu_hex = String::from_utf8_lossy(&payload).trim().to_string();
            let done = {
                let mut guard = modem.lock().await;
                guard.submit_pdu(&pdu_hex)
            };
            write_half.write_all(done.response.as_bytes()).await?;
            write_half.flush().await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncBufReadExt;

    #[tokio::test]
    async fn bridge_answers_the_initialize_sequence() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let modem = Arc::new(tokio::sync::Mutex::new(Modem::default()));

        tokio::spawn(async move {
            if let Ok((stream, _)) = listener.accept().await {
                let _ = serve(stream, modem).await;
            }
        });

        let stream = TcpStream::connect(addr).await.unwrap();
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);

        write_half.write_all(b"ATE0\r").await.unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        assert_eq!(line.trim(), "OK");

        write_half.write_all(b"AT+CPIN?\r").await.unwrap();
        line.clear();
        reader.read_line(&mut line).await.unwrap();
        assert!(line.contains("+CPIN: READY"));
        line.clear();
        reader.read_line(&mut line).await.unwrap();
        assert_eq!(line.trim(), "OK");
    }
}
