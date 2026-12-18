use anyhow::{Context, Result, ensure};
use reqwest::{
    Client, Url,
    dns::{Addrs, Name, Resolve, Resolving},
};
use std::{
    net::{IpAddr, SocketAddr},
    sync::{Arc, LazyLock},
    time::Duration,
};

/// An owner-added cloud connection must use a DNS name over TLS. Numeric
/// LAN addresses and .local belong to the separate existing local transport.
pub(crate) fn custom_endpoint(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && !matches!(url.port(), Some(0))
        && url.host_str().is_some_and(|host| {
            let host = host.trim_end_matches('.');
            host.contains('.')
                && host.parse::<IpAddr>().is_err()
                && !host.ends_with(".local")
                && !host.ends_with(".localhost")
                && !host.ends_with(".internal")
        })
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, c, _] = v.octets();
            !matches!(
                (a, b, c),
                (0 | 10 | 127 | 224..=255, _, _)
                    | (100, 64..=127, _)
                    | (169, 254, _)
                    | (172, 16..=31, _)
                    | (192, 0, 0 | 2)
                    | (192, 88, 99)
                    | (192, 168, _)
                    | (198, 18 | 19, _)
                    | (198, 51, 100)
                    | (203, 0, 113)
            )
        }
        IpAddr::V6(v) => {
            let [a, b, ..] = v.segments();
            // Global unicast only; exclude special-purpose, documentation,
            // transition and mapped ranges (including tunnels to IPv4).
            (0x2000..=0x3fff).contains(&a)
                && !(a == 0x2001 && (b < 0x0200 || b == 0x0db8))
                && !matches!(a, 0x2002 | 0x3fff)
        }
    }
}

fn public_addrs(addrs: impl IntoIterator<Item = SocketAddr>) -> Result<Vec<SocketAddr>> {
    let addrs: Vec<_> = addrs.into_iter().collect();
    ensure!(
        !addrs.is_empty() && addrs.iter().all(|addr| public_ip(addr.ip())),
        "Custom provider DNS must resolve only to public addresses"
    );
    Ok(addrs)
}

struct PublicDns;
impl Resolve for PublicDns {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            use std::net::ToSocketAddrs;
            // Reqwest connects using these exact checked addresses, so there
            // is no second unchecked DNS lookup after validation.
            let name = name.as_str().to_owned();
            let addresses = tokio::task::spawn_blocking(move || {
                public_addrs((name.as_str(), 0).to_socket_addrs()?)
            })
            .await??;
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

static CLIENT: LazyLock<Result<Client, reqwest::Error>> = LazyLock::new(|| {
    Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(Arc::new(PublicDns))
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(900))
        .build()
});

pub(crate) fn client(endpoint: &str) -> Result<&'static Client> {
    ensure!(
        Url::parse(endpoint).is_ok_and(|url| custom_endpoint(&url)),
        "Expected an approved custom HTTPS provider"
    );
    CLIENT
        .as_ref()
        .context("Custom provider transport unavailable")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_provider_requires_an_explicit_cloud_grant() {
        let url = "https://gateway.example/openai/v1";
        let mut settings = crate::model::Settings {
            endpoint: url.into(),
            ..Default::default()
        };
        assert!(settings.check().is_err());
        settings.custom_provider = true;
        settings.check().unwrap();
        assert!(settings.cloud());
        assert_eq!(settings.endpoint, url);
        for endpoint in [
            "http://gateway.example/v1",
            "https://111.1.1.1/v1",
            "https://gateway.localhost/v1",
            "https://gateway.example:0/v1",
            "https://user:secret@gateway.example/v1",
            "https://gateway.example/v1?credential=secret",
            "https://gateway.example/v1#secret",
        ] {
            assert!(
                !custom_endpoint(&Url::parse(endpoint).unwrap()),
                "{endpoint}"
            );
        }
        let mut local = crate::model::Settings {
            endpoint: "http://127.0.0.1:1234/v1".into(),
            custom_provider: true,
            ..Default::default()
        };
        local.check().unwrap();
        assert!(!local.cloud());
        assert!(!local.custom_provider);
        let mut builtin = crate::model::Settings {
            endpoint: "https://api.openai.com".into(),
            custom_provider: true,
            ..Default::default()
        };
        builtin.check().unwrap();
        assert_eq!(builtin.endpoint, crate::model::CLOUD[0]);
        assert!(builtin.cloud());
        assert!(!builtin.custom_provider);
    }

    #[test]
    fn addresses_must_all_be_public() {
        let v4 = "93.184.216.34:0".parse().unwrap();
        let v6 = "[2606:4700::1111]:0".parse().unwrap();
        assert_eq!(public_addrs([v4, v6]).unwrap(), [v4, v6]);
        for addr in [
            "0.0.0.0:0",
            "127.0.0.1:0",
            "10.1.2.3:0",
            "100.64.1.2:0",
            "169.254.1.2:0",
            "192.168.1.5:0",
            "172.20.1.2:0",
            "224.1.2.3:0",
            "192.0.2.42:0",
            "198.18.1.2:0",
            "[::1]:0",
            "[::ffff:127.0.0.1]:0",
            "[fd00::1]:0",
            "[fe80::1]:0",
            "[64:ff9b::a01:203]:0",
            "[2001:db8::1]:0",
            "[2002:7f00:1::1]:0",
        ] {
            assert!(public_addrs([v4, addr.parse().unwrap()]).is_err(), "{addr}");
        }
        assert!(public_addrs([]).is_err());
    }
}
