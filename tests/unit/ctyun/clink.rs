use super::*;
use sha2::{Digest, Sha256};

struct SequentialRandom(u8);

impl rand::TryRng for SequentialRandom {
    type Error = std::convert::Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        let mut bytes = [0; 4];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }
    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        let mut bytes = [0; 8];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }
    fn try_fill_bytes(&mut self, bytes: &mut [u8]) -> Result<(), Self::Error> {
        for byte in bytes {
            *byte = self.0;
            self.0 = self.0.wrapping_add(1);
        }
        Ok(())
    }
}
impl TryCryptoRng for SequentialRandom {}

#[test]
fn redq_matches_reference_vector() {
    let mut challenge = vec![0; 182];
    challenge[..4].copy_from_slice(b"REDQ");
    challenge[49..177].fill(0xff);
    challenge[176] = 0xc5;
    challenge[179..182].copy_from_slice(&[1, 0, 1]);
    let response = redq_response(&challenge, &mut SequentialRandom(0)).unwrap();
    assert_eq!(
        hex::encode(Sha256::digest(response)),
        "5c68887672231fb4675559a9dda74e74d3d08108ee9562b0895cf99127aaff69"
    );
    assert!(redq_response(b"REDQ", &mut SequentialRandom(0)).is_err());
    challenge[48] = 1;
    assert!(redq_response(&challenge, &mut SequentialRandom(0)).is_err());
}

#[test]
fn messages_have_reference_layout() {
    let user = frame(118, b"abc", true).unwrap();
    assert_eq!(
        user,
        [
            118, 0, 11, 0, 0, 0, 3, 0, 0, 0, 8, 0, 0, 0, b'a', b'b', b'c'
        ]
    );
    let packet = login(7, "token", "device", "account").unwrap();
    assert_eq!(&packet[..10], &[112, 0, 60, 0, 0, 0, 7, 0, 0, 0]);
    assert_eq!(&packet[10..18], &[6, 0, 0, 0, 36, 0, 0, 0]);
    assert!(login(7, "bad\0token", "device", "account").is_err());
}

#[test]
fn invalid_endpoint_and_formal_credentials_are_rejected() {
    let mut info = json!({"desktopId": 7, "host": "server", "port": "443", "clinkLvsOutHost": "127.0.0.1:443"});
    assert!(Connection::parse(&info, false, "device").is_ok());
    assert!(Connection::parse(&info, true, "device").is_err());
    info["clinkLvsOutHost"] = json!("attacker@127.0.0.1");
    assert!(Connection::parse(&info, false, "device").is_err());
}

#[test]
fn handshake_cannot_extend_an_expired_window() {
    let route = json!({"desktopId":7, "host":"server", "port":"443", "clinkLvsOutHost":"localhost:443", "token":"token", "tenantMemberAccount":"account"});
    let info = Connection::parse(&route, true, "device").unwrap();
    let mut socket = WebSocket::from_raw_socket(
        std::io::Cursor::new(Vec::new()),
        tungstenite::protocol::Role::Client,
        None,
    );
    run(
        &mut socket,
        &info,
        (1, "user", "device"),
        true,
        Instant::now(),
        || panic!("late login"),
    )
    .unwrap();
    assert!(socket.get_ref().get_ref().is_empty());
}

#[test]
fn formal_session_exchanges_login_and_heartbeat() {
    use std::{
        net::TcpListener,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        thread,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        let handshake = socket.read().unwrap().into_text().unwrap();
        let handshake: Value = serde_json::from_str(&handshake).unwrap();
        assert_eq!(handshake["servername"], "server:443");
        assert!(socket.read().unwrap().into_data().starts_with(b"REDQ"));
        let mut challenge = vec![0; 182];
        challenge[..4].copy_from_slice(b"REDQ");
        challenge[49..177].fill(0xff);
        challenge[176] = 0xc5;
        challenge[179..182].copy_from_slice(&[1, 0, 1]);
        socket.send(Message::Binary(challenge.into())).unwrap();
        assert_eq!(socket.read().unwrap().into_data().len(), 132);
        socket
            .send(Message::Binary(frame(103, &[], false).unwrap().into()))
            .unwrap();
        assert_eq!(
            &socket.read().unwrap().into_data()[..2],
            &118u16.to_le_bytes()
        );
        assert_eq!(
            &socket.read().unwrap().into_data()[..2],
            &112u16.to_le_bytes()
        );
        socket
            .send(Message::Binary(
                frame(136, &0u32.to_le_bytes(), false).unwrap().into(),
            ))
            .unwrap();
        for kind in [113u16, 104, 116, 7] {
            assert_eq!(
                &socket.read().unwrap().into_data()[..2],
                &kind.to_le_bytes()
            );
        }
        assert!(matches!(socket.read(), Ok(Message::Close(_))));
    });
    let stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let (mut socket, _) = tungstenite::client("ws://localhost/", stream).unwrap();
    let value = json!({"desktopId": 7, "host": "server", "port": "443", "clinkLvsOutHost": address.to_string(), "token": "token", "tenantMemberAccount": "account"});
    let info = Connection::parse(&value, true, "device").unwrap();
    let online = Arc::new(AtomicBool::new(false));
    let flag = online.clone();
    run(
        &mut socket,
        &info,
        (123, "user", "device"),
        true,
        Instant::now() + Duration::from_millis(6500),
        move || flag.store(true, Ordering::SeqCst),
    )
    .unwrap();
    assert!(online.load(Ordering::SeqCst));
    server.join().unwrap();
}
