//! Remote image fetch against a local test server: no internet (#59).

use std::time::{Duration, Instant};

use sprig_images::{FetchConfig, FetchError, Fetcher};
use sprig_test_support::{Route, TestServer};

/// A short time limit, so the time-limit test is fast.
const TEST_TIMEOUT: Duration = Duration::from_millis(300);

fn fetcher() -> Fetcher {
    Fetcher::new(FetchConfig::new("Sprigphora-test/0"))
}

#[test]
fn an_image_loads() {
    let server = TestServer::start([("/a.png", Route::ok(b"bytes".to_vec()))]);
    assert_eq!(fetcher().fetch(&server.url("/a.png")).unwrap(), b"bytes");
    assert_eq!(server.requests(), 1);
}

#[test]
fn an_error_status_is_an_error() {
    let server = TestServer::start([]);
    assert_eq!(
        fetcher().fetch(&server.url("/missing.png")),
        Err(FetchError::Status(404))
    );
}

#[test]
fn a_body_over_the_limit_is_refused() {
    let server = TestServer::start([
        ("/big.png", Route::ok(vec![0u8; 11])),
        ("/ok.png", Route::ok(vec![0u8; 10])),
    ]);
    let fetcher = Fetcher::new(FetchConfig {
        max_bytes: 10,
        ..FetchConfig::new("test")
    });
    assert_eq!(
        fetcher.fetch(&server.url("/big.png")),
        Err(FetchError::TooLarge(10))
    );
    assert_eq!(fetcher.fetch(&server.url("/ok.png")).unwrap().len(), 10);
}

#[test]
fn a_body_with_no_length_still_has_the_limit() {
    // No `Content-Length` to check first: the read itself stops.
    let server = TestServer::start([("/lie.png", Route::ok(vec![0u8; 64]).no_length())]);
    let fetcher = Fetcher::new(FetchConfig {
        max_bytes: 8,
        ..FetchConfig::new("test")
    });
    assert_eq!(
        fetcher.fetch(&server.url("/lie.png")),
        Err(FetchError::TooLarge(8))
    );
}

#[test]
fn a_server_that_does_not_answer_times_out() {
    let server = TestServer::start([("/slow.png", Route::stall())]);
    let fetcher = Fetcher::new(FetchConfig {
        timeout: TEST_TIMEOUT,
        ..FetchConfig::new("test")
    });
    let start = Instant::now();
    assert_eq!(
        fetcher.fetch(&server.url("/slow.png")),
        Err(FetchError::Timeout)
    );
    assert!(start.elapsed() < TEST_TIMEOUT * 10, "{:?}", start.elapsed());
}

#[test]
fn redirects_are_followed_up_to_the_limit() {
    let server = TestServer::start([
        ("/r1", Route::redirect("/r2")),
        ("/r2", Route::redirect("/r3")),
        ("/r3", Route::ok(b"end".to_vec())),
    ]);
    let fetcher = Fetcher::new(FetchConfig {
        max_redirects: 2,
        ..FetchConfig::new("test")
    });
    assert_eq!(fetcher.fetch(&server.url("/r1")).unwrap(), b"end");
    let fetcher = Fetcher::new(FetchConfig {
        max_redirects: 1,
        ..FetchConfig::new("test")
    });
    assert_eq!(
        fetcher.fetch(&server.url("/r1")),
        Err(FetchError::TooManyRedirects)
    );
}

#[test]
fn a_redirect_loop_stops() {
    let server = TestServer::start([("/loop", Route::redirect("/loop"))]);
    assert_eq!(
        fetcher().fetch(&server.url("/loop")),
        Err(FetchError::TooManyRedirects)
    );
    assert_eq!(
        server.requests(),
        sprig_images::fetch::MAX_REDIRECTS as usize + 1
    );
}

#[test]
fn a_redirect_to_a_link_local_address_is_blocked() {
    let server = TestServer::start([(
        "/meta",
        Route::redirect("http://169.254.169.254/latest/meta-data/"),
    )]);
    assert_eq!(
        fetcher().fetch(&server.url("/meta")),
        Err(FetchError::LinkLocal)
    );
}

#[test]
fn a_redirect_to_a_file_url_is_refused() {
    let server = TestServer::start([("/file", Route::redirect("file:///etc/passwd"))]);
    assert_eq!(
        fetcher().fetch(&server.url("/file")),
        Err(FetchError::BadRedirect)
    );
}

#[test]
fn the_request_tells_the_server_nothing_extra() {
    let server = TestServer::start([("/a.png", Route::ok(b"x".to_vec()))]);
    // Credentials in the URL are not sent.
    let url = server
        .url("/a.png")
        .replace("http://", "http://user:secret@");
    assert_eq!(fetcher().fetch(&url).unwrap(), b"x");
    let heads = server.heads();
    assert_eq!(heads.len(), 1);
    let head = heads[0].to_ascii_lowercase();
    assert!(head.starts_with("get /a.png "), "{head}");
    assert!(head.contains("user-agent: sprigphora-test/0\r\n"), "{head}");
    for name in ["authorization", "cookie", "referer"] {
        assert!(!head.contains(&format!("{name}:")), "{name} in {head}");
    }
}

#[test]
fn other_schemes_are_refused_with_no_request() {
    for url in ["file:///etc/passwd", "ftp://example.com/a.png", "not a url"] {
        assert_eq!(fetcher().fetch(url), Err(FetchError::BadUrl), "{url}");
    }
}
