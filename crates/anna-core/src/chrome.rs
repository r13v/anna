use std::env;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::Utc;
use image::ImageFormat;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{AnnaError, Capture, Frame, Point, Result, Snapshot};

pub const MAX_MESSAGE_SIZE: usize = 48 * 1024 * 1024;
pub const HEADER_BYTES: usize = 4;
const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
const METADATA_LIMIT: usize = 500;
const PNG_DATA_URL_PREFIX: &str = "data:image/png;base64,";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChromeCommand {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: Uuid,
}

pub struct ChromeWire;

impl ChromeWire {
    pub fn decode_length(header: [u8; HEADER_BYTES]) -> Option<usize> {
        let size = u32::from_le_bytes(header) as usize;
        if (1..=MAX_MESSAGE_SIZE).contains(&size) {
            return Some(size);
        }

        None
    }

    pub fn frame(payload: &[u8]) -> Result<Vec<u8>> {
        if payload.len() > MAX_MESSAGE_SIZE {
            return Err(AnnaError::new("Chrome message exceeds maximum size."));
        }

        let length = u32::try_from(payload.len())
            .map_err(|_| AnnaError::new("Chrome message exceeds maximum size."))?;
        let mut framed = Vec::with_capacity(HEADER_BYTES + payload.len());
        framed.extend_from_slice(&length.to_le_bytes());
        framed.extend_from_slice(payload);

        Ok(framed)
    }

    pub fn windows_pipe_name() -> String {
        if let Ok(custom) = env::var("ANNA_CHROME_PIPE")
            && !custom.is_empty()
        {
            return custom;
        }

        let user = env::var("USERNAME").unwrap_or_else(|_| "user".to_owned());
        let sanitized: String = user
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        let suffix = if sanitized.is_empty() {
            "user"
        } else {
            &sanitized
        };

        format!(r"\\.\pipe\anna-chrome-{suffix}")
    }
}

pub struct BrowserCapture;

impl BrowserCapture {
    pub fn decode(payload: &Value, app: &str) -> Result<(Snapshot, Point)> {
        let anchor = payload
            .get("anchor")
            .and_then(Value::as_object)
            .and_then(|obj| {
                let x = obj.get("x")?.as_f64()?;
                let y = obj.get("y")?.as_f64()?;
                (x.is_finite() && y.is_finite()).then_some(Point { x, y })
            })
            .ok_or_else(|| AnnaError::new(format!("{app} returned no selection position.")))?;

        let max_encoded_len = (MAX_IMAGE_BYTES / 3 + 1) * 4 + PNG_DATA_URL_PREFIX.len();
        let raw_image = payload
            .get("image")
            .and_then(Value::as_str)
            .filter(|raw| raw.starts_with(PNG_DATA_URL_PREFIX) && raw.len() <= max_encoded_len)
            .ok_or_else(|| AnnaError::new(format!("{app} returned an invalid capture.")))?;

        let encoded = &raw_image[PNG_DATA_URL_PREFIX.len()..];
        let png = STANDARD
            .decode(encoded)
            .map_err(|_| AnnaError::new(format!("{app} returned an invalid capture.")))?;
        if png.len() > MAX_IMAGE_BYTES || image::guess_format(&png).ok() != Some(ImageFormat::Png) {
            return Err(AnnaError::new(format!("{app} returned an invalid capture.")));
        }

        let raw_url = payload
            .get("url")
            .and_then(Value::as_str)
            .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
            .ok_or_else(|| AnnaError::new(format!("{app} returned an invalid capture.")))?;

        let frame_obj = payload
            .get("frame")
            .and_then(Value::as_object)
            .ok_or_else(|| AnnaError::new(format!("{app} returned an invalid capture.")))?;
        let frame = Frame {
            x: frame_obj
                .get("x")
                .and_then(Value::as_f64)
                .ok_or_else(|| AnnaError::new(format!("{app} returned an invalid capture.")))?,
            y: frame_obj
                .get("y")
                .and_then(Value::as_f64)
                .ok_or_else(|| AnnaError::new(format!("{app} returned an invalid capture.")))?,
            width: frame_obj
                .get("width")
                .and_then(Value::as_f64)
                .ok_or_else(|| AnnaError::new(format!("{app} returned an invalid capture.")))?,
            height: frame_obj
                .get("height")
                .and_then(Value::as_f64)
                .ok_or_else(|| AnnaError::new(format!("{app} returned an invalid capture.")))?,
        };

        if !frame.is_normalized() {
            return Err(AnnaError::new(format!(
                "{app} returned invalid element bounds."
            )));
        }

        let click = match payload.get("click") {
            Some(Value::Null) | None => None,
            Some(raw_click) => {
                let obj = raw_click.as_object().ok_or_else(|| {
                    AnnaError::new(format!("{app} returned an invalid click position."))
                })?;
                let x = obj.get("x").and_then(Value::as_f64).ok_or_else(|| {
                    AnnaError::new(format!("{app} returned an invalid click position."))
                })?;
                let y = obj.get("y").and_then(Value::as_f64).ok_or_else(|| {
                    AnnaError::new(format!("{app} returned an invalid click position."))
                })?;
                if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
                    return Err(AnnaError::new(format!(
                        "{app} returned an invalid click position."
                    )));
                }
                Some(Point { x, y })
            }
        };

        let field = |name: &str| -> Option<String> {
            payload
                .get(name)
                .and_then(Value::as_str)
                .map(|s| s.chars().take(METADATA_LIMIT).collect())
        };

        let capture = Capture {
            app: app.to_owned(),
            title: field("title"),
            url: Some(raw_url.to_owned()),
            role: field("role"),
            label: field("label"),
            selector: field("selector"),
            selected_text: field("selectedText"),
            context_note: field("contextNote"),
            frame,
            click,
            captured_at: Utc::now(),
        };

        Ok((Snapshot { capture, png }, anchor))
    }
}
