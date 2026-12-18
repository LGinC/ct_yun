use std::fs::{self, OpenOptions};
use std::io::{self, Cursor, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use image::{DynamicImage, ImageFormat, ImageReader, Limits, RgbaImage, imageops::FilterType};

const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;
const MAX_DIMENSION: u32 = 2048;

fn decode_image(bytes: &[u8]) -> Result<(DynamicImage, &'static str)> {
    ensure!(bytes.len() <= MAX_IMAGE_BYTES, "验证码图片超过 2 MiB");
    let format = image::guess_format(bytes).context("无法识别验证码图片格式")?;
    let extension = match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        _ => bail!("验证码图片仅支持 PNG、JPEG 和 GIF"),
    };
    let make_reader = || {
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        let mut limits = Limits::default();
        limits.max_image_width = Some(MAX_DIMENSION);
        limits.max_image_height = Some(MAX_DIMENSION);
        limits.max_alloc = Some(32 * 1024 * 1024);
        reader.limits(limits);
        reader
    };
    let (width, height) = make_reader()
        .into_dimensions()
        .context("验证码图片尺寸无效")?;
    ensure!(
        width > 0 && height > 0 && width <= MAX_DIMENSION && height <= MAX_DIMENSION,
        "验证码图片尺寸无效"
    );
    Ok((
        make_reader().decode().context("无法解码验证码图片")?,
        extension,
    ))
}

struct CaptchaFile(PathBuf);

impl Drop for CaptchaFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn save_image(data_dir: &Path, bytes: &[u8], extension: &str) -> Result<CaptchaFile> {
    fs::create_dir_all(data_dir).context("无法创建数据目录")?;
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = data_dir.join(format!(
        "captcha-{}-{timestamp}.{extension}",
        std::process::id()
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path).context("无法保存验证码图片")?;
    let guard = CaptchaFile(path);
    let written = file.write_all(bytes);
    drop(file);
    written.context("无法写入验证码图片")?;
    Ok(guard)
}

fn composite(pixel: image::Rgba<u8>) -> [u8; 3] {
    let alpha = u32::from(pixel.0[3]);
    let blend = |value: u8| ((u32::from(value) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
    [blend(pixel.0[0]), blend(pixel.0[1]), blend(pixel.0[2])]
}

fn render_image(image: &DynamicImage, output: &mut impl Write) -> io::Result<()> {
    let image: RgbaImage = image.resize(76, 80, FilterType::Triangle).to_rgba8();
    for row in (0..image.height()).step_by(2) {
        for column in 0..image.width() {
            let top = composite(*image.get_pixel(column, row));
            let bottom = if row + 1 < image.height() {
                composite(*image.get_pixel(column, row + 1))
            } else {
                [255, 255, 255]
            };
            write!(
                output,
                "\x1b[38;2;{};{};{}m\x1b[48;2;{};{};{}m▀",
                top[0], top[1], top[2], bottom[0], bottom[1], bottom[2]
            )?;
        }
        writeln!(output, "\x1b[0m")?;
    }
    Ok(())
}

fn validate_answer(answer: String) -> Result<String> {
    let answer = answer.trim();
    ensure!(!answer.is_empty(), "验证码不能为空");
    ensure!(
        answer.len() <= 128 && !answer.chars().any(char::is_control),
        "验证码内容无效"
    );
    Ok(answer.to_owned())
}

fn read_answer() -> Result<String> {
    let mut answer = String::new();
    ensure!(io::stdin().read_line(&mut answer)? != 0, "未收到验证码输入");
    validate_answer(answer)
}

pub(super) fn prompt_image(data_dir: &Path, bytes: &[u8]) -> Result<String> {
    let (image, extension) = decode_image(bytes)?;
    let file = save_image(data_dir, bytes, extension)?;
    let answer = (|| -> Result<String> {
        let stdout = io::stdout();
        let use_color = stdout.is_terminal()
            && std::env::var_os("NO_COLOR").is_none()
            && std::env::var_os("TERM").as_deref() != Some(std::ffi::OsStr::new("dumb"));
        let mut output = stdout.lock();
        if use_color {
            render_image(&image, &mut output)?;
        }
        writeln!(output, "验证码图片已临时保存至 {}", file.0.display())?;
        writeln!(
            output,
            "如果数据目录挂载到宿主机 ./data，可打开 ./data/{}",
            file.0.file_name().unwrap_or_default().to_string_lossy()
        )?;
        write!(output, "请输入图片验证码：")?;
        output.flush()?;
        drop(output);
        read_answer()
    })();
    let cleanup = fs::remove_file(&file.0).context("无法删除临时验证码图片");
    match (answer, cleanup) {
        (Err(error), _) | (_, Err(error)) => Err(error),
        (Ok(answer), Ok(())) => Ok(answer),
    }
}

pub(super) fn prompt_sms() -> Result<String> {
    if io::stdin().is_terminal() {
        validate_answer(
            rpassword::prompt_password("请输入短信验证码：").context("无法读取短信验证码")?,
        )
    } else {
        write!(io::stderr(), "请输入短信验证码：")?;
        io::stderr().flush()?;
        read_answer()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/auth/captcha.rs"]
mod tests;
