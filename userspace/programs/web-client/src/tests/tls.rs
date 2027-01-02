// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Certificates, and HTTP/2, with a server that has both.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use dukui::{Reason, Secret, Url};
use http_body_util::Full;
use hyper::service::service_fn;
use hyper::{Request, Response, Version, http};
use hyper_util::rt::{TokioExecutor, TokioIo};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, date_time_ymd};
use rustls::ServerConfig;
use rustls::crypto::ring;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_rustls::TlsAcceptor;

use super::server::{client_of, nobody, short};
use crate::web::ForTests;
use crate::{Client, Detour, Distrust, Limits, Problem};

/// An authority of the tests' own.
struct Authority {
    issuer: Issuer<'static, KeyPair>,
    certificate: CertificateDer<'static>,
}

impl Authority {
    fn new() -> Authority {
        let mut about = CertificateParams::new(Vec::new()).unwrap();
        about.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let key = KeyPair::generate().unwrap();
        let certificate = about.self_signed(&key).unwrap().der().clone();
        Authority { issuer: Issuer::new(about, key), certificate }
    }
}

/// What a server was asked: the version and the headers.
type Seen = Arc<Mutex<Vec<(Version, String)>>>;

/// The beginning of a server's answer to a request, by its number from 0 on.
type Begins = fn(usize) -> http::response::Builder;

fn well(_number: usize) -> http::response::Builder {
    Response::builder()
}

/// A server on this computer with a certificate for `name`, which is good in
/// the years `from` to `until`, and whose answers begin as `begins` says.
async fn server(
    authority: &Authority,
    name: &str,
    (from, until): (i32, i32),
    begins: Begins,
) -> (SocketAddr, Seen) {
    let mut about = CertificateParams::new(vec![name.to_owned()]).unwrap();
    about.not_before = date_time_ymd(from, 1, 1);
    about.not_after = date_time_ymd(until, 1, 1);
    let key = KeyPair::generate().unwrap();
    let certificate = about.signed_by(&key, &authority.issuer).unwrap().der().clone();
    let key = PrivateKeyDer::Pkcs8(key.serialize_der().into());
    let mut config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .unwrap();
    config.alpn_protocols = vec![b"h2".to_vec()];
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let seen = Seen::default();
    let kept = Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (acceptor, kept) = (acceptor.clone(), Arc::clone(&kept));
            tokio::spawn(async move {
                let Ok(stream) = acceptor.accept(stream).await else { return };
                let answer = service_fn(move |asked: Request<hyper::body::Incoming>| {
                    let number = {
                        let mut kept = kept.lock().unwrap();
                        kept.push((asked.version(), format!("{:?}", asked.headers())));
                        kept.len() - 1
                    };
                    let soup = Full::new(Bytes::from_static(b"soup"));
                    let answer = begins(number).body(soup).unwrap();
                    async { Ok::<_, Infallible>(answer) }
                });
                let _ = hyper::server::conn::http2::Builder::new(TokioExecutor::new())
                    .serve_connection(TokioIo::new(stream), answer)
                    .await;
            });
        }
    });
    (at, seen)
}

fn client(at: SocketAddr, authority: &CertificateDer<'static>) -> Client {
    let names = vec![("a.example".to_owned(), at)];
    let only = ForTests { names, authority: authority.clone() };
    client_of(Client::builder("tests/1").limits(short()), only, true)
}

fn url(at: SocketAddr) -> Url {
    Url::parse(&format!("https://a.example:{}/", at.port())).unwrap()
}

#[tokio::test]
async fn a_server_with_http_2_is_talked_to_so_over_one_connection() {
    let authority = Authority::new();
    let (at, seen) = server(&authority, "a.example", (2020, 2099), well).await;
    let client = client(at, &authority.certificate);
    for _ in 0..3 {
        let answer = client.get(&url(at)).send().await.unwrap();
        assert_eq!(answer.text().unwrap(), "soup");
    }
    let seen = seen.lock().unwrap();
    assert!(seen.len() == 3 && seen.iter().all(|(version, _)| *version == Version::HTTP_2));
}

#[tokio::test]
async fn nothing_is_sent_to_a_server_that_cannot_prove_who_it_is() {
    let (authority, year) = (Authority::new(), (2020, 2099));
    let other = server(&authority, "b.example", year, well).await;
    let expired = server(&authority, "a.example", (2000, 2001), well).await;
    let not_yet = server(&authority, "a.example", (2098, 2099), well).await;
    let good = server(&authority, "a.example", year, well).await;
    for ((at, seen), trusted, why, words) in [
        (other, &authority.certificate, Distrust::OtherName, "for another name"),
        (expired, &authority.certificate, Distrust::Expired, "out of date"),
        (not_yet, &authority.certificate, Distrust::NotYet, "not valid yet"),
        (good, &nobody(), Distrust::Unknown, "vouches"),
    ] {
        let request = client(at, trusted).get(&url(at)).bearer(&Secret::new("5eca3e"));
        let problem = request.send().await.unwrap_err();
        assert_eq!(problem, Problem::NotTrusted { host: "a.example".into(), why });
        let said = problem.reason().in_english();
        assert!(said.contains("a.example") && said.contains(words), "{said}");
        assert!(seen.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn a_server_that_sends_a_request_into_the_clear_is_not_followed() {
    let authority = Authority::new();
    let begins = |_| Response::builder().status(302).header("location", "http://localhost/");
    let (at, _) = server(&authority, "a.example", (2020, 2099), begins).await;
    let problem = client(at, &authority.certificate).get(&url(at)).send().await.unwrap_err();
    assert_eq!(problem, Problem::SentOn { host: "a.example".into(), why: Detour::InTheClear });
}

#[tokio::test]
async fn a_connection_that_died_unseen_is_found_out_before_the_server_counts_as_slow() {
    let authority = Authority::new();
    // The whole connection stands still, and not only one answer.
    let begins = |number| {
        if number == 1 {
            std::thread::sleep(Duration::from_secs(3));
        }
        Response::builder()
    };
    // The client's own thread goes on meanwhile.
    let far = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let certificate = authority.certificate.clone();
    let server = async move { server(&authority, "a.example", (2020, 2099), begins).await };
    let (at, seen) = far.spawn(server).await.unwrap();
    let names = vec![("a.example".to_owned(), at)];
    let only = ForTests { names, authority: certificate };
    let limits = Limits { quiet: Duration::from_secs(2), ..Limits::default() };
    let client = client_of(Client::builder("tests/1").limits(limits), only, false);
    for _ in 0..2 {
        assert_eq!(client.get(&url(at)).send().await.unwrap().text().unwrap(), "soup");
    }
    assert_eq!(seen.lock().unwrap().len(), 3, "it was made again on another connection");
    far.shutdown_background();
}
