//! On-device macOS Translation framework bridge (macOS 26+).
//! Compiled from `swift/macos_translate.swift` in `build.rs` and linked directly
//! into the app binary so codesigning and universal builds stay single-binary.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub enum NativeTranslateError {
    UnsupportedOs,
    PackNotInstalled,
    UnsupportedPair,
    Failed(String),
}

impl NativeTranslateError {
    pub fn localized_message(&self, target_locale: &str) -> String {
        let en = target_locale.to_ascii_lowercase().starts_with("en");
        match self {
            Self::UnsupportedOs => {
                if en {
                    "macOS native offline translation requires macOS 26 or later. Switch to AI translation in Settings."
                        .into()
                } else {
                    "macOS 原生离线翻译需要 macOS 26 及以上版本，可在「基础设置 → 通用」中切换为 AI 翻译。"
                        .into()
                }
            }
            Self::PackNotInstalled => {
                if en {
                    "macOS offline translation language packs are not downloaded yet. Open System Settings → General → Language & Region → Translation Languages to download English & Chinese (Simplified)."
                        .into()
                } else {
                    "本机尚未下载 macOS 离线翻译语言包，请前往「系统设置 → 通用 → 语言与地区 → 翻译语言」下载英文与简体中文语言包。"
                        .into()
                }
            }
            Self::UnsupportedPair => {
                if en {
                    "This language pair is not supported by macOS native translation.".into()
                } else {
                    "macOS 原生翻译暂不支持当前语言对。".into()
                }
            }
            Self::Failed(detail) => {
                if en {
                    format!("macOS native translation failed ({detail}).")
                } else {
                    format!("macOS 原生翻译失败（{detail}）。")
                }
            }
        }
    }
}

#[derive(Serialize)]
struct InputItem<'a> {
    id: &'a str,
    text: &'a str,
}

#[derive(Serialize)]
struct InputPayload<'a> {
    source: &'a str,
    target: &'a str,
    items: Vec<InputItem<'a>>,
}

#[derive(Deserialize)]
struct OutputItem {
    id: String,
    text: String,
}

#[derive(Deserialize)]
struct OutputPayload {
    ok: bool,
    code: Option<String>,
    message: Option<String>,
    #[serde(default)]
    items: Vec<OutputItem>,
}

#[cfg(target_os = "macos")]
extern "C" {
    fn traday_macos_translate_batch(input_json: *const std::ffi::c_char) -> *mut std::ffi::c_char;
    fn traday_macos_string_free(ptr: *mut std::ffi::c_char);
}

/// Translates `(id, text)` items synchronously via macOS `Translation.framework`.
/// Call from `tokio::task::spawn_blocking` so the async runtime is never blocked.
pub fn translate_batch(
    source_lang: &str,
    target_lang: &str,
    items: &[(String, String)],
) -> std::result::Result<HashMap<String, String>, NativeTranslateError> {
    if items.is_empty() {
        return Ok(HashMap::new());
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (source_lang, target_lang);
        return Err(NativeTranslateError::UnsupportedOs);
    }
    #[cfg(target_os = "macos")]
    {
        let payload = InputPayload {
            source: source_lang,
            target: target_lang,
            items: items
                .iter()
                .map(|(id, text)| InputItem {
                    id: id.as_str(),
                    text: text.as_str(),
                })
                .collect(),
        };
        let encoded = serde_json::to_string(&payload)
            .map_err(|e| NativeTranslateError::Failed(e.to_string()))?;
        let c_input = std::ffi::CString::new(encoded)
            .map_err(|_| NativeTranslateError::Failed("input contains null byte".into()))?;

        let raw_ptr = unsafe { traday_macos_translate_batch(c_input.as_ptr()) };
        if raw_ptr.is_null() {
            return Err(NativeTranslateError::Failed("empty native response".into()));
        }
        let raw_str = unsafe {
            let text = std::ffi::CStr::from_ptr(raw_ptr)
                .to_string_lossy()
                .into_owned();
            traday_macos_string_free(raw_ptr);
            text
        };
        let parsed: OutputPayload = serde_json::from_str(&raw_str)
            .map_err(|e| NativeTranslateError::Failed(format!("invalid native json: {e}")))?;
        if !parsed.ok {
            return match parsed.code.as_deref() {
                Some("unsupported_os") => Err(NativeTranslateError::UnsupportedOs),
                Some("pack_not_installed") => Err(NativeTranslateError::PackNotInstalled),
                Some("unsupported_pair") => Err(NativeTranslateError::UnsupportedPair),
                _ => Err(NativeTranslateError::Failed(
                    parsed.message.unwrap_or_else(|| "unknown error".to_owned()),
                )),
            };
        }
        Ok(parsed
            .items
            .into_iter()
            .map(|item| (item.id, item.text))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_batch_short_circuits_and_errors_are_localized() {
        let out = translate_batch("en-US", "zh-Hans-CN", &[]).unwrap();
        assert!(out.is_empty());
        assert!(NativeTranslateError::UnsupportedOs
            .localized_message("zh-CN")
            .contains("macOS 26"));
        assert!(NativeTranslateError::UnsupportedOs
            .localized_message("en")
            .contains("macOS 26"));
        assert!(NativeTranslateError::PackNotInstalled
            .localized_message("zh-CN")
            .contains("翻译语言"));
        assert!(NativeTranslateError::PackNotInstalled
            .localized_message("en")
            .contains("Translation Languages"));
    }
}
