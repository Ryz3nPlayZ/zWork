//! Asset source: the zWork brand SVG on top of the full GPUI Kit Lucide icon catalog.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match path {
            // The one font the SVG renderer asks us for: with Inter in its place, text in
            // diagrams matches the app on every computer.
            "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/fonts/Inter-Regular.ttf").as_slice()))),
            "brand/zwork-ink.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/zwork-ink.svg").as_slice()))),
            "brand/zwork-paper.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/zwork-paper.svg").as_slice()))),
            "zwork.svg" | "brand/zwork.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/zwork.svg").as_slice()))),
            "brand/google-blue.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/google-blue.svg").as_slice()))),
            "brand/google-green.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/google-green.svg").as_slice()))),
            "brand/google-yellow.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/google-yellow.svg").as_slice()))),
            "brand/google-red.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/google-red.svg").as_slice()))),
            "brand/claude.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/claude.svg").as_slice()))),
            "brand/openai.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/openai.svg").as_slice()))),
            "brand/opencode.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/opencode.svg").as_slice()))),
            "brand/deepseek.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/deepseek.svg").as_slice()))),
            "brand/qwen.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/qwen.svg").as_slice()))),
            "brand/kimi.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/kimi.svg").as_slice()))),
            "brand/zai.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/zai.svg").as_slice()))),
            "brand/minimax.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/minimax.svg").as_slice()))),
            "brand/xiaomi.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/xiaomi.svg").as_slice()))),
            "brand/grok.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/grok.svg").as_slice()))),
            "brand/gemini.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/gemini.svg").as_slice()))),
            "brand/meta.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/meta.svg").as_slice()))),
            "brand/mistral.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/mistral.svg").as_slice()))),
            "brand/ollama.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/ollama.svg").as_slice()))),
            "brand/bytedance.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/bytedance.svg").as_slice()))),
            "brand/baidu.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/baidu.svg").as_slice()))),
            "brand/perplexity.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/perplexity.svg").as_slice()))),
            "brand/nvidia.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/nvidia.svg").as_slice()))),
            "brand/google.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/google.svg").as_slice()))),
            _ => gpui_kit::assets::AllAssets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::AllAssets.list(path)
    }
}
