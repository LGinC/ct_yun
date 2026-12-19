use super::*;
use ecb::cipher::BlockEncryptMut;

#[test]
fn decrypt_accepts_whitespace_and_rejects_bad_padding() {
    let key = b"0123456789abcdef";
    let cipher = ecb::Encryptor::<Aes128>::new_from_slice(key).unwrap();
    let encrypted = cipher.encrypt_padded_vec_mut::<Pkcs7>(b"session-key");
    let value = STANDARD.encode(encrypted);
    assert_eq!(
        decrypt(&format!("{} \r\n{}", &value[..4], &value[4..]), key).unwrap(),
        b"session-key"
    );
    assert!(decrypt("!", key).is_err());
    assert!(decrypt("", key).is_err());
    assert!(decrypt(&value, b"bad-key").is_err());
}

#[test]
fn signing_sorts_query_and_changes_with_body() {
    let first = signature(&[("b", "2"), ("a", "1")], b"test", "key", "123", "random");
    assert_eq!(
        first,
        "2b6bddff48858b30df336ce20aaf10970aef28f079fc9a61c84923f8abff18e6"
    );
    assert_eq!(
        first,
        signature(&[("a", "1"), ("b", "2")], b"test", "key", "123", "random")
    );
    assert_ne!(
        first,
        signature(
            &[("a", "1"), ("b", "2")],
            b"different",
            "key",
            "123",
            "random"
        )
    );
}

#[test]
fn models_prefer_available_chat_and_sse_requires_event() {
    let models = vec![
        json!({"keyModel":"offline","status":"offline","type":"text"}),
        json!({"keyModel":"image","status":"available","type":"image"}),
        json!({"keyModel":"good","status":"avaiable","type":"chat"}),
    ];
    assert_eq!(choose_model(&models), Some("good"));
    assert_eq!(choose_model(&models[..2]), None);
    assert_eq!(
        choose_model(&[json!({"keyModel":" ","status":"available","type":"text"})]),
        None
    );
    assert_eq!(
        choose_model(&[json!({"keyModel":"live","status":"AVAILABLE","type":"TEXT"})]),
        Some("live")
    );
    assert!(validate_sse(b"data: [DONE]\n").is_err());
    assert!(validate_sse(b"data: null\n").is_err());
    assert!(validate_sse(b"data: {\"status\":\"finish\"}\n\ndata: [DONE]\n").is_ok());
    assert!(validate_sse(b"data: {\"error\":{}}\n").is_err());
}

#[test]
fn each_eai_request_has_a_total_timeout() -> Result<()> {
    let client = Client::builder().no_proxy().build()?;
    let gateway = base_headers(client.get("https://example.com"), "test").build()?;
    assert_eq!(gateway.timeout(), Some(&REQUEST_TIMEOUT));
    let signed = signed(
        client.get("https://example.com"),
        "test",
        "key",
        "",
        &[],
        &[],
    )?
    .build()?;
    assert_eq!(signed.timeout(), Some(&REQUEST_TIMEOUT));
    Ok(())
}

#[test]
fn gateway_rejects_unsafe_urls() {
    assert!(origin(&json!({"eai":{"privateHost":"http://example.com"}})).is_err());
    assert!(origin(&json!({"eai":{"privateHost":"https://example.com/path"}})).is_err());
    assert!(origin(&json!({"eai":{"privateHost":"https://example.com"}})).is_ok());
}

#[test]
fn public_key_accepts_rsa_encodings_and_encrypts() -> Result<()> {
    use rsa::{BoxedUint, pkcs1::EncodeRsaPublicKey, pkcs8::EncodePublicKey};

    let modulus = BoxedUint::from_be_slice_vartime(&[0xff; 256]);
    let expected = PublicKey::new(modulus, BoxedUint::from(65537u32))?;
    let spki = STANDARD.encode(expected.to_public_key_der()?.as_bytes());
    let pkcs1 = STANDARD.encode(expected.to_pkcs1_der()?.as_bytes());
    let pem = format!("-----BEGIN PUBLIC KEY-----\n{spki}\n-----END PUBLIC KEY-----");
    for encoded in [spki, pkcs1, pem] {
        let key = public_key(&encoded)?;
        assert_eq!(key, expected);
        assert_eq!(key.pkcs1v15_encrypt(b"0123456789abcdef")?.len(), 256);
    }
    assert!(public_key("aGVsbG8=").is_err());
    assert!(public_key("!").is_err());
    Ok(())
}
