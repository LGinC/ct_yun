use super::*;

fn png(width: u32, height: u32) -> Vec<u8> {
    let image = DynamicImage::new_rgba8(width, height);
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png).unwrap();
    bytes.into_inner()
}

#[test]
fn rejects_unsupported_oversized_and_invalid_dimensions() {
    assert!(decode_image(b"not an image").is_err());
    assert!(decode_image(&vec![0; MAX_IMAGE_BYTES + 1]).is_err());
    assert!(decode_image(&png(MAX_DIMENSION + 1, 1)).is_err());
    assert_eq!(decode_image(&png(2, 2)).unwrap().1, "png");
}

#[test]
fn file_is_removed_and_answer_is_validated() {
    let directory = std::env::temp_dir().join(format!(
        "ct-yun-captcha-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let file = save_image(&directory, &png(2, 2), "png").unwrap();
    let path = file.0.clone();
    assert!(path.exists());
    drop(file);
    assert!(!path.exists());
    fs::remove_dir(directory).unwrap();
    assert_eq!(validate_answer(" 1234\n".into()).unwrap(), "1234");
    assert!(validate_answer(" \n".into()).is_err());
}

#[test]
fn renders_transparent_pixel_as_white() {
    assert_eq!(composite(image::Rgba([0, 0, 0, 0])), [255, 255, 255]);
    let mut output = Vec::new();
    render_image(&DynamicImage::new_rgba8(1, 1), &mut output).unwrap();
    assert!(String::from_utf8(output).unwrap().contains("▀"));
}
