use std::io::Cursor;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use reqwest::Url;
use sqlx::SqlitePool;
use tokio::sync::Semaphore;

const MAX_BYTES: usize = 4 * 1024 * 1024;
static DOWNLOADS: Semaphore = Semaphore::const_new(4);

#[derive(Clone, Copy, Debug)]
pub struct Distance {
    pub full: u32,
    pub artwork: u32,
}

pub async fn distance(pool: &SqlitePool, a: Option<&str>, b: Option<&str>) -> Option<Distance> {
    let (a, b) = (a?, b?);
    let (a, b) = tokio::join!(signature(pool, a), signature(pool, b));
    let ((full_a, art_a), (full_b, art_b)) = (a?, b?);
    Some(Distance {
        full: (full_a ^ full_b).count_ones(),
        artwork: (art_a ^ art_b).count_ones(),
    })
}

async fn signature(pool: &SqlitePool, url: &str) -> Option<(u128, u128)> {
    let url = Url::parse(url).ok()?;
    if url.scheme() != "https"
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let host = url.domain()?.to_owned();
    let stored: Option<String> = sqlx::query_scalar(
        "SELECT signature FROM catalog_cover_signatures WHERE url = ? AND expires_at > unixepoch()",
    )
    .bind(url.as_str())
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();
    if let Some(stored) = stored {
        let (full, art) = stored.split_once(':')?;
        return Some((
            u128::from_str_radix(full, 16).ok()?,
            u128::from_str_radix(art, 16).ok()?,
        ));
    }

    let _permit = DOWNLOADS.try_acquire().ok()?;
    let bytes = tokio::time::timeout(Duration::from_secs(5), download(url.clone(), host))
        .await
        .ok()??;
    let signature = tokio::task::spawn_blocking(move || decode(&bytes))
        .await
        .ok()??;
    let _ = sqlx::query(
        "INSERT INTO catalog_cover_signatures VALUES (?, ?, unixepoch()+604800)
         ON CONFLICT(url) DO UPDATE SET signature=excluded.signature, expires_at=excluded.expires_at"
    ).bind(url.as_str()).bind(format!("{:032x}:{:032x}",signature.0,signature.1)).execute(pool).await;
    Some(signature)
}

async fn download(url: Url, host: String) -> Option<Vec<u8>> {
    let ips: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 443))
        .await
        .ok()?
        .collect();
    if ips.is_empty() || !ips.iter().all(|addr| public_ip(addr.ip())) {
        return None;
    }
    // Pin the validated addresses and disallow redirects so a metadata cover
    // cannot cause the server to fetch private network resources.
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(&host, &ips)
        .build()
        .ok()?;
    let mut response = client
        .get(url)
        .header(reqwest::header::USER_AGENT, "Mozilla/5.0")
        .header(reqwest::header::REFERER, format!("https://{host}/"))
        .send()
        .await
        .ok()?;
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|n| n > MAX_BYTES as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > MAX_BYTES {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_broadcast()
                || a == 0
                || a >= 224
                || a == 100 && (64..=127).contains(&b)
                || a == 198 && matches!(b, 18 | 19)
                || a == 192 && b == 0 && matches!(c, 0 | 2)
                || a == 198 && b == 51 && c == 100
                || a == 203 && b == 0 && c == 113)
        }
        // Limit to allocated global unicast space, excluding documentation
        // and transition ranges that can embed non-public IPv4 addresses.
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            a & 0xe000 == 0x2000 && a != 0x2002 && !(a == 0x2001 && (b <= 0x01ff || b == 0x0db8))
        }
    }
}

fn decode(bytes: &[u8]) -> Option<(u128, u128)> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?.into_luma8();
    // Translated editions often replace the text in the bottom half. Compare
    // both the entire cover and the same central artwork band.
    let top = image.height() / 10;
    let height = image.height() * 45 / 100;
    if image.width() < 32 || height < 16 {
        return None;
    }
    let artwork = image::imageops::crop_imm(&image, 0, top, image.width(), height).to_image();
    Some((gradient(&image)?, gradient(&artwork)?))
}

fn gradient(image: &image::GrayImage) -> Option<u128> {
    let horizontal = image::imageops::resize(image, 9, 8, image::imageops::FilterType::Triangle);
    let vertical = image::imageops::resize(image, 8, 9, image::imageops::FilterType::Triangle);
    let mut hash = 0_u128;
    for y in 0..8 {
        for x in 0..8 {
            hash = (hash << 1) | u128::from(horizontal[(x, y)][0] > horizontal[(x + 1, y)][0]);
            hash = (hash << 1) | u128::from(vertical[(x, y)][0] > vertical[(x, y + 1)][0]);
        }
    }
    // Flat placeholder images are not evidence of a shared work.
    (hash.count_ones() >= 16 && hash.count_ones() <= 112).then_some(hash)
}
