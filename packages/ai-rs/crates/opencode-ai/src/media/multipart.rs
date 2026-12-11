//! Pure-Rust RFC 7578 `multipart/form-data` encoder matching `packages/ai/src/protocols/utils/media-input.ts`.

use bytes::{BufMut, Bytes, BytesMut};
use serde_json::{Map, Value};

use crate::schema::options::deep_merge_json;

const DEFAULT_BOUNDARY: &str = "----OpenCodeFormBoundary7f9a3e2c1b4d8a6f";

/// How scalar JSON arrays are expanded into repeated multipart fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatArrays {
    /// Repeat with the bare key name (`keyterms`, `keyterms`).
    Key,
    /// Repeat with `[]` suffix (`timestamp_granularities[]`, `languages[]`).
    KeyBrackets,
}

#[derive(Debug, Clone)]
enum Part {
    Text {
        name: String,
        value: String,
    },
    File {
        name: String,
        filename: String,
        content_type: String,
        data: Bytes,
    },
}

/// Deterministic `multipart/form-data` body builder.
#[derive(Debug, Clone)]
pub struct MultipartForm {
    boundary: String,
    parts: Vec<Part>,
}

impl Default for MultipartForm {
    fn default() -> Self {
        Self::new()
    }
}

impl MultipartForm {
    pub fn new() -> Self {
        Self {
            boundary: DEFAULT_BOUNDARY.to_owned(),
            parts: Vec::new(),
        }
    }

    pub fn add_text(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.parts.push(Part::Text {
            name: name.into(),
            value: value.into(),
        });
    }

    pub fn add_file(
        &mut self,
        name: impl Into<String>,
        filename: impl Into<String>,
        content_type: impl Into<String>,
        data: impl Into<Bytes>,
    ) {
        self.parts.push(Part::File {
            name: name.into(),
            filename: filename.into(),
            content_type: content_type.into(),
            data: data.into(),
        });
    }

    /// Merge `fields` with `overlay` (dropping keys in `reserved`) and append each non-null entry.
    ///
    /// Mirrors `MediaInput.appendFields` in `packages/ai/src/protocols/utils/media-input.ts`.
    pub fn append_fields(
        &mut self,
        mut fields: Map<String, Value>,
        overlay: Option<&Map<String, Value>>,
        reserved: &[&str],
        repeat_arrays: Option<RepeatArrays>,
    ) {
        if let Some(ov) = overlay {
            let mut filtered = Map::new();
            for (k, v) in ov {
                if !reserved.contains(&k.as_str()) {
                    filtered.insert(k.clone(), v.clone());
                }
            }
            deep_merge_json(&mut fields, filtered);
        }

        for (key, value) in fields {
            if value.is_null() {
                continue;
            }
            if let Some(mode) = repeat_arrays
                && let Value::Array(items) = &value
                && items.iter().all(is_scalar)
            {
                let field_name = match mode {
                    RepeatArrays::Key => key.clone(),
                    RepeatArrays::KeyBrackets => format!("{key}[]"),
                };
                for item in items {
                    self.add_text(field_name.clone(), scalar_to_string(item));
                }
                continue;
            }
            match value {
                Value::String(s) => self.add_text(key, s),
                other => {
                    let encoded = serde_json::to_string(&other).unwrap_or_default();
                    self.add_text(key, encoded);
                }
            }
        }
    }

    /// Encode all parts into `(content_type_header, body_bytes)`.
    pub fn encode(self) -> (String, Bytes) {
        let mut buf = BytesMut::new();
        for part in self.parts {
            buf.put_slice(b"--");
            buf.put_slice(self.boundary.as_bytes());
            buf.put_slice(b"\r\n");
            match part {
                Part::Text { name, value } => {
                    buf.put_slice(b"Content-Disposition: form-data; name=\"");
                    buf.put_slice(escape_header_param(&name).as_bytes());
                    buf.put_slice(b"\"\r\n\r\n");
                    buf.put_slice(value.as_bytes());
                    buf.put_slice(b"\r\n");
                }
                Part::File {
                    name,
                    filename,
                    content_type,
                    data,
                } => {
                    buf.put_slice(b"Content-Disposition: form-data; name=\"");
                    buf.put_slice(escape_header_param(&name).as_bytes());
                    buf.put_slice(b"\"; filename=\"");
                    buf.put_slice(escape_header_param(&filename).as_bytes());
                    buf.put_slice(b"\"\r\nContent-Type: ");
                    buf.put_slice(content_type.as_bytes());
                    buf.put_slice(b"\r\n\r\n");
                    buf.put_slice(&data);
                    buf.put_slice(b"\r\n");
                }
            }
        }
        buf.put_slice(b"--");
        buf.put_slice(self.boundary.as_bytes());
        buf.put_slice(b"--\r\n");
        let content_type = format!("multipart/form-data; boundary={}", self.boundary);
        (content_type, buf.freeze())
    }
}

fn is_scalar(value: &Value) -> bool {
    matches!(value, Value::String(_) | Value::Number(_) | Value::Bool(_))
}

fn scalar_to_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

fn escape_header_param(value: &str) -> String {
    value
        .replace('\r', "%0D")
        .replace('\n', "%0A")
        .replace('"', "%22")
}
