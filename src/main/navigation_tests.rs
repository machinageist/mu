use super::*;
use std::net::TcpListener;
use std::time::Duration;

fn server(response: Vec<u8>) -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut request = [0; 8192];
        let count = stream.read(&mut request).unwrap();
        let _ = stream.write_all(&response);
        String::from_utf8_lossy(&request[..count]).into_owned()
    });
    (url, handle)
}

#[test]
fn navigation_get_is_uncredentialed_and_succeeds() {
    let (url, handle) = server(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 2\r\n\r\nok".to_vec(),
    );
    let page = fetch_navigation(&url).unwrap();
    let request = handle.join().unwrap().to_ascii_lowercase();
    assert!(request.starts_with("get / http/"));
    assert!(!request.contains("authorization:"));
    assert!(!request.contains("cookie:"));
    assert_eq!(page.parts[0].0, "ok");
}

#[test]
fn navigation_does_not_expand_curl_url_globs() {
    let (url, handle) = server(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 2\r\n\r\nok".to_vec(),
    );
    let result = fetch_navigation(&format!("{url}[1-2]"));
    let request = handle.join().unwrap();
    assert!(result.is_ok());
    assert!(request.starts_with("GET /[1-2] HTTP/"), "{request}");
}

#[test]
fn navigation_rejects_oversized_stream_and_http_errors() {
    let mut response = b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n".to_vec();
    response.extend(vec![b'x'; NAVIGATION_RESPONSE_LIMIT as usize + 1]);
    let (url, handle) = server(response);
    assert!(fetch_navigation(&url).is_err());
    handle.join().unwrap();
    let (url, handle) = server(b"HTTP/1.1 500 Error\r\nContent-Length: 0\r\n\r\n".to_vec());
    assert!(fetch_navigation(&url).is_err());
    handle.join().unwrap();
}

#[test]
fn navigation_rejects_url_credentials_and_redirect_credentials() {
    assert!(fetch_navigation("http://user:secret@127.0.0.1:9/").is_err());
    let (url, handle) = server(b"HTTP/1.1 302 Found\r\nLocation: http://user:secret@127.0.0.1:9/\r\nContent-Length: 0\r\n\r\n".to_vec());
    assert!(fetch_navigation(&url).is_err());
    handle.join().unwrap();
}

#[test]
fn history_evicts_oldest_to_stay_within_byte_limit() {
    let page = |size| Source {
        parts: vec![("x".repeat(size), Format::Html)],
        title: String::new(),
        base: None,
        images: ImageMode::Never,
        failure: None,
        language: None,
        final_url: None,
    };
    let view = pager::PageView { top: 0, left: 0 };
    let mut pages = Vec::new();
    cache_page(&mut pages, page(NAVIGATION_CACHE_LIMIT / 2 + 1), view);
    cache_page(&mut pages, page(NAVIGATION_CACHE_LIMIT / 2 + 1), view);
    assert_eq!(pages.len(), 1);
    cache_page(&mut pages, page(NAVIGATION_CACHE_LIMIT + 1), view);
    assert!(pages.is_empty());
}

#[test]
fn navigation_times_out_when_server_stalls() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let mut request = [0; 8192];
        let _ = stream.read(&mut request);
        // EOF arrives when the timed-out client closes its connection.
        let _ = stream.read(&mut request);
    });
    let start = std::time::Instant::now();
    assert!(fetch_navigation(&url).is_err());
    assert!(start.elapsed() < Duration::from_secs(20));
    handle.join().unwrap();
}
