pub fn read_http_request(stream: &mut std::net::TcpStream) {
    let mut headers = Vec::new();
    while !headers.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        std::io::Read::read_exact(stream, &mut byte).expect("complete fixture request header");
        headers.push(byte[0]);
        assert!(headers.len() <= 16 * 1024, "bounded fixture headers");
    }
    let headers = String::from_utf8(headers).expect("fixture HTTP headers");
    let length = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length").then(|| {
                value
                    .trim()
                    .parse::<usize>()
                    .expect("fixture content length")
            })
        })
        .unwrap_or(0);
    assert!(length <= 16 * 1024, "bounded fixture body");
    std::io::Read::read_exact(stream, &mut vec![0; length]).expect("complete fixture request body");
}
