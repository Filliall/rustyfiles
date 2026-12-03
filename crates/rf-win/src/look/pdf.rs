//! PDF preview renderer on Linux using poppler's `pdfinfo` and `pdftoppm` if installed.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::thumbs::Bgra;

pub const MAX_WIDTH: u32 = 4096;

#[derive(Debug, PartialEq, Eq)]
pub enum PdfError {
    Password,
    Unreadable,
}

impl std::fmt::Display for PdfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PdfError::Password => "the PDF is protected with a password",
            PdfError::Unreadable => "the file can't be read as a PDF",
        })
    }
}

impl std::error::Error for PdfError {}

pub struct Pdf {
    path: PathBuf,
    password: Option<String>,
    pages: u32,
}

impl Pdf {
    pub fn open(path: &Path, password: Option<&str>) -> anyhow::Result<Pdf> {
        let mut cmd = Command::new("pdfinfo");
        if let Some(pw) = password {
            cmd.args(["-upw", pw]);
        }
        let out = cmd.arg(path).output().map_err(|_| PdfError::Unreadable)?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
            if err.contains("password") || err.contains("incorrect") {
                return Err(PdfError::Password.into());
            }
            return Err(PdfError::Unreadable.into());
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let pages = text
            .lines()
            .find_map(|l| l.strip_prefix("Pages:").and_then(|v| v.trim().parse::<u32>().ok()))
            .unwrap_or(1);
        Ok(Pdf {
            path: path.to_path_buf(),
            password: password.map(str::to_string),
            pages,
        })
    }

    pub fn page_count(&self) -> u32 {
        self.pages
    }

    pub fn page_size(&self, _index: u32) -> anyhow::Result<(f32, f32)> {
        Ok((612.0, 792.0))
    }

    pub fn render(&self, index: u32, width: u32) -> anyhow::Result<Bgra> {
        let page_num = (index + 1).to_string();
        let scale = width.clamp(64, MAX_WIDTH).to_string();
        let mut cmd = Command::new("pdftoppm");
        cmd.args(["-png", "-singlefile", "-f", &page_num, "-l", &page_num, "-scale-to-x", &scale, "-scale-to-y", "-1"]);
        if let Some(pw) = &self.password {
            cmd.args(["-upw", pw]);
        }
        let out = cmd.arg(&self.path).output().map_err(|_| PdfError::Unreadable)?;
        if !out.status.success() || out.stdout.is_empty() {
            return Err(PdfError::Unreadable.into());
        }
        let img = image::load_from_memory_with_format(&out.stdout, image::ImageFormat::Png)?.into_rgba8();
        let (w, h) = img.dimensions();
        let mut data = img.into_raw();
        for px in data.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        Ok(Bgra { width: w, height: h, data })
    }
}
