use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread;

use devpilot::http;

/// A server that answers each request with what `answer` makes of its first line.
fn server(answer: fn(&str) -> &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/image.wsl", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let head: Vec<String> =
                BufReader::new(&stream).lines().map(Result::unwrap).take_while(|line| !line.is_empty()).collect();
            stream.write_all(answer(&head[0]).as_bytes()).unwrap();
        }
    });
    url
}

#[test]
fn a_size_is_read_without_downloading() {
    let url = server(|_| "HTTP/1.1 200 OK\r\nContent-Length: 380000000\r\nConnection: close\r\n\r\n");
    assert_eq!(http::size(&url), Some(380_000_000));
}

#[test]
fn a_server_that_refuses_head_is_asked_for_one_byte() {
    let url = server(|request| match request.starts_with("HEAD") {
        true => "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        false => {
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-0/12345\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx"
        }
    });
    assert_eq!(http::size(&url), Some(12345));
}

#[test]
fn an_unknown_size_is_none() {
    let url = server(|_| "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    assert_eq!(http::size(&url), None);
}
