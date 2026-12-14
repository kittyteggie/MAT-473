//! services.py — validación de direcciones y resolución de los destinos reales.
use parking_lot::Mutex;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tagbot_core::{Result, TagError};
use tokio::time::Instant;

pub const PRIVATE_ADDRESS: &str = "Los tags HTTP solo pueden acceder a direcciones públicas.";
pub(crate) const NETWORK_ERROR: &str =
    "No se pudo descargar la URL: revisa su disponibilidad y la conexión.";

pub fn is_public_address(address: &str) -> bool {
    address
        .split('%')
        .next()
        .and_then(|s| s.parse().ok())
        .is_some_and(public)
}

// ipaddress de CPython 3.13 incluye excepciones IANA y distingue CGNAT de una IP privada.
fn public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => match ip.octets() {
            [192, 0, 0, 9 | 10] => true,
            [0 | 10 | 127 | 224..=255, ..]
            | [100, 64..=127, ..]
            | [169, 254, ..]
            | [172, 16..=31, ..]
            | [192, 0, 0 | 2, _]
            | [192, 168, ..]
            | [198, 18 | 19, ..]
            | [198, 51, 100, _]
            | [203, 0, 113, _] => false,
            _ => true,
        },
        IpAddr::V6(ip) => match ip.segments() {
            [0x2001, 1, 0, 0, 0, 0, 0, 1 | 2]
            | [0x2001, 3 | 0x20..=0x3f, ..]
            | [0x2001, 4, 0x112, ..] => true,
            [0, 0, 0, 0, 0, 0, 0, 0 | 1]
            | [0x64, 0xff9b, 1, ..]
            | [0x100, 0, 0, 0, ..]
            | [0x2001, 0..=0x1ff | 0xdb8, ..]
            | [0x2002, ..]
            | [0x3fff, 0..=0xfff, ..]
            | [0xfc00..=0xfdff | 0xfe80..=0xfebf | 0xff00..=0xffff, ..] => false,
            _ => true,
        },
    }
}

type Records = Arc<[SocketAddr]>;
#[cfg(test)]
type Lookup = Arc<dyn Fn(&str) -> Vec<IpAddr> + Send + Sync>;

#[derive(Default, Clone)]
pub struct PublicResolver {
    cache: Arc<Mutex<HashMap<String, (Instant, Records)>>>,
    #[cfg(test)]
    pub(crate) allow: Option<IpAddr>,
    #[cfg(test)]
    pub(crate) lookup: Option<Lookup>,
}

impl PublicResolver {
    pub(crate) fn validate(&self, ip: IpAddr) -> Result<()> {
        #[cfg(test)]
        if self.allow == Some(ip) {
            return Ok(());
        }
        if public(ip) {
            Ok(())
        } else {
            Err(TagError::new(PRIVATE_ADDRESS))
        }
    }

    async fn lookup_host(&self, host: &str) -> Result<Records> {
        #[cfg(test)]
        if let Some(lookup) = &self.lookup {
            return Ok(lookup(host)
                .into_iter()
                .map(|ip| SocketAddr::new(ip, 0))
                .collect());
        }
        tokio::net::lookup_host((host, 0))
            .await
            .map(|iter| iter.collect())
            .map_err(|_| TagError::new(NETWORK_ERROR))
    }

    pub(crate) async fn records(&self, host: &str) -> Result<Records> {
        if host.trim_end_matches('.').eq_ignore_ascii_case("localhost") {
            return Err(TagError::new(PRIVATE_ADDRESS));
        }
        if let Some((when, records)) = self.cache.lock().get(host)
            && when.elapsed() < Duration::from_secs(300)
        {
            return Ok(Arc::clone(records));
        }
        let records = self.lookup_host(host).await?;
        if records.is_empty() {
            return Err(TagError::new(NETWORK_ERROR));
        }
        for addr in records.iter() {
            self.validate(addr.ip())?;
        }
        // Se guardan las IP verificadas, no solo el veredicto. El conector usa esas mismas IP.
        let mut cache = self.cache.lock();
        if cache.len() > 2000 {
            cache.clear();
        }
        cache.insert(host.to_owned(), (Instant::now(), Arc::clone(&records)));
        Ok(records)
    }
}

impl Resolve for PublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let resolver = self.clone();
        Box::pin(async move {
            let records = resolver.records(name.as_str()).await?;
            let addrs: Addrs = Box::new((0..records.len()).map(move |i| records[i]));
            Ok(addrs)
        })
    }
}
