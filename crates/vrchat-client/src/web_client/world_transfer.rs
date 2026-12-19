use super::{
    build_http_client_with_redirects, is_vrchat_asset_download_url, Error, Result, WebClient,
};
use reqwest::{
    header::{ACCEPT_ENCODING, CONTENT_RANGE, LOCATION},
    Response, StatusCode, Url,
};
use tokio::io::{AsyncWrite, AsyncWriteExt, BufWriter};

const LIMIT: u64 = 2 * 1024 * 1024 * 1024;

fn rejected() -> Error {
    Error::Custom("Invalid or incomplete Windows world package".into())
}

fn valid_header(header: &[u8], length: u64) -> bool {
    if !header.starts_with(b"UnityFS\0") || header.len() < 32 {
        return false;
    }
    let mut offset = 12;
    for _ in 0..2 {
        let Some(end) = header
            .get(offset..)
            .and_then(|tail| tail.iter().position(|byte| *byte == 0))
        else {
            return false;
        };
        offset += end + 1;
    }
    header.get(offset..offset + 8) == Some(length.to_be_bytes().as_slice())
}

async fn receive(
    mut response: Response,
    mut output: impl AsyncWrite + Unpin,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<()> {
    if response.status() != StatusCode::OK || response.headers().contains_key(CONTENT_RANGE) {
        return Err(rejected());
    }
    let total = response
        .content_length()
        .filter(|size| (128..=LIMIT).contains(size))
        .ok_or_else(rejected)?;
    let mut received = 0;
    let mut header = Vec::with_capacity(128);
    progress(0, total);
    while let Some(chunk) = response.chunk().await.map_err(|_| rejected())? {
        received += chunk.len() as u64;
        if received > total {
            return Err(rejected());
        }
        if header.len() < 128 {
            header.extend_from_slice(&chunk[..chunk.len().min(128 - header.len())]);
            if header.len() == 128 && !valid_header(&header, total) {
                return Err(rejected());
            }
        }
        output.write_all(&chunk).await?;
        progress(received, total);
    }
    if received != total {
        return Err(rejected());
    }
    output.flush().await?;
    Ok(())
}

impl WebClient {
    pub async fn download_world_package(
        &self,
        url: &str,
        output: std::fs::File,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<()> {
        let mut target = Url::parse(url).map_err(|_| rejected())?;
        let client = build_http_client_with_redirects(
            self.jar.clone(),
            self.proxy_url.as_deref(),
            &self.user_agent,
            false,
        )?;
        for _ in 0..=5 {
            if !is_vrchat_asset_download_url(&target) {
                return Err(rejected());
            }
            let response = client
                .get(target.clone())
                .header(ACCEPT_ENCODING, "identity")
                .send()
                .await
                .map_err(|_| Error::Custom("World transfer unavailable".into()))?;
            if response.status().is_redirection() {
                let location = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .ok_or_else(rejected)?;
                target = target.join(location).map_err(|_| rejected())?;
                continue;
            }
            let mut writer =
                BufWriter::with_capacity(256 * 1024, tokio::fs::File::from_std(output));
            receive(response, &mut writer, progress).await?;
            writer.into_inner().sync_all().await?;
            return Ok(());
        }
        Err(rejected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, BufReader};

    async fn fixture(status: &str, body: &[u8], length: u64) -> Response {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let head =
            format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
        let data = body.to_vec();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut headers = BufReader::new(&mut socket).lines();
            loop {
                let line = headers
                    .next_line()
                    .await
                    .unwrap()
                    .expect("incomplete request");
                if line.is_empty() {
                    break;
                }
            }
            socket.write_all(head.as_bytes()).await.unwrap();
            socket.write_all(&data).await.unwrap();
        });
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("http://{addr}/"))
            .send()
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn requires_complete_success_and_matching_unityfs_size() {
        let mut body = vec![0; 512];
        body[..8].copy_from_slice(b"UnityFS\0");
        body[11] = 8;
        body[14..22].copy_from_slice(&512u64.to_be_bytes());
        let mut bytes = Vec::new();
        receive(fixture("200 OK", &body, 512).await, &mut bytes, &|_, _| {})
            .await
            .unwrap();
        assert_eq!(bytes, body);
        for (status, size) in [
            ("403 Forbidden", 512),
            ("206 Partial Content", 512),
            ("200 OK", 513),
            ("200 OK", LIMIT + 1),
        ] {
            assert!(receive(
                fixture(status, &body, size).await,
                tokio::io::sink(),
                &|_, _| {}
            )
            .await
            .is_err());
        }
        body[21] = 1;
        assert!(receive(
            fixture("200 OK", &body, 512).await,
            tokio::io::sink(),
            &|_, _| {}
        )
        .await
        .is_err());
        assert!(!valid_header(&[b'<'; 128], 512));
    }
}
