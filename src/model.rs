use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, RequestBuilder, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};

pub const LOCAL: &str = "http://127.0.0.1:8080/v1";

pub const CLOUD: [&str; 3] = [
    "https://api.openai.com/v1",
    "https://generativelanguage.googleapis.com/v1beta/openai",
    "https://openrouter.ai/api/v1",
];
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub endpoint: String,
    pub model: String,
    pub max_tokens: u32,
    pub context_limit: u32,
    pub reasoning: u32,
    pub temperature: f32,
    pub theme: String,
    pub language: String,
    pub compact: bool,
    pub memory: bool,
    pub protect_tests: bool,
    pub runtime: String,
    pub reviewers: u8,
    pub permit_commands: bool,
    #[serde(skip)]
    pub key: Option<String>,
    pub mode: String,
    #[serde(skip)]
    pub allow_shell: bool,
    #[serde(skip)]
    pub autonomous: bool,
    #[serde(skip)]
    pub web_scope: Option<String>,
    #[serde(skip)]
    pub browser: Option<std::sync::Arc<crate::browser::Browser>>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            endpoint: LOCAL.into(),
            model: "qwen4-35b".into(),
            max_tokens: 3072,
            context_limit: 16384,
            reasoning: 32,
            temperature: 0.2,
            theme: "dark".into(),
            language: "ru".into(),
            compact: true,
            memory: true,
            protect_tests: true,
            runtime: "auto".into(),
            reviewers: 0,
            permit_commands: true,
            key: None,
            allow_shell: true,
            autonomous: false,
            web_scope: None,
            browser: None,
            mode: "agent".into(),
        }
    }
}
impl Settings {
    pub fn check(&mut self) -> Result<()> {
        let mut url = Url::parse(self.endpoint.trim()).context("Неверный адрес сервера")?;
        ensure!(
            (CLOUD.contains(&url.as_str().trim_end_matches('/'))
                || (url.scheme() == "http"
                    && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
                    && url.path().starts_with('/')))
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "Выберите провайдера или укажите локальный HTTP-адрес"
        );
        if url.path() == "/" {
            url.set_path("/v1");
        }
        self.endpoint = url.as_str().trim_end_matches('/').into();
        ensure!(
            matches!(self.language.as_str(), "ru" | "en"),
            "Unsupported language"
        );
        self.model = self.model.trim().to_string();
        ensure!(
            !self.model.is_empty() && self.model.len() <= 300,
            "Введите имя модели"
        );
        ensure!(
            (256..=16384).contains(&self.max_tokens)
                && (1024..=2097152).contains(&self.context_limit)
                && self.reasoning <= 2048
                && (0.0..=2.0).contains(&self.temperature),
            "Проверьте параметры генерации"
        );
        ensure!(
            self.reviewers <= 3
                && matches!(self.theme.as_str(), "light" | "dark" | "system")
                && matches!(self.mode.as_str(), "agent" | "plan" | "chat")
                && matches!(self.runtime.as_str(), "auto" | "node" | "rust" | "python"),
            "Проверьте режим"
        );
        Ok(())
    }
    pub fn qwen(&self) -> bool {
        self.endpoint == LOCAL && self.model == "qwen4-35b"
    }
    pub fn cloud(&self) -> bool {
        CLOUD.contains(&self.endpoint.as_str())
    }
    pub fn set_key(&mut self, old: &Settings, args: &Value) -> Result<()> {
        self.key = if args["forget_key"] == true {
            None
        } else if let Some(s) = args["api_key"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            ensure!(
                s.len() <= 4096 && s.bytes().all(|b| b.is_ascii_graphic()),
                "Invalid API key"
            );
            Some(s.into())
        } else if old.endpoint == self.endpoint {
            old.key.clone()
        } else {
            None
        };
        Ok(())
    }
    fn authorize(&self, req: RequestBuilder) -> Result<RequestBuilder> {
        let key = self.key.clone().or_else(|| {
            if self.endpoint == LOCAL {
                std::env::var("EARAI_API_KEY").ok()
            } else {
                None
            }
        });
        ensure!(
            !self.cloud() || key.is_some(),
            "Введите API-ключ для этого провайдера"
        );
        Ok(if let Some(k) = key {
            req.bearer_auth(k)
        } else {
            req
        })
    }
    pub async fn models(&self, client: &Client) -> Result<Vec<String>> {
        let response = self
            .authorize(client.get(format!("{}/models", self.endpoint)))?
            .timeout(Duration::from_secs(4))
            .send()
            .await
            .context("Сервер модели недоступен")?;
        ensure!(
            response.status().is_success(),
            "Сервер вернул HTTP {}",
            response.status()
        );
        let mut response = response;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(
                bytes.len() + chunk.len() <= 8 * 1024 * 1024,
                "Model list too large"
            );
            bytes.extend_from_slice(&chunk);
        }
        let data: Value = serde_json::from_slice(&bytes)?;
        let names: Vec<_> = data["data"]
            .as_array()
            .context("Сервер не вернул список моделей")?
            .iter()
            .filter_map(|m| {
                m["id"]
                    .as_str()
                    .filter(|s| s.len() <= 300)
                    .map(String::from)
            })
            .take(2000)
            .collect();
        ensure!(!names.is_empty(), "Нет загруженных моделей");
        Ok(names)
    }
    pub async fn active_context(&self, client: &Client) -> Option<u32> {
        if !self.qwen() {
            return None;
        }
        let url = Url::parse(&self.endpoint).ok()?.join("/props").ok()?;
        let mut response = self
            .authorize(client.get(url))
            .ok()?
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .ok()?;
        let mut buffer = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if buffer.len() + chunk.len() > 1024 * 1024 {
                return None;
            }
            buffer.extend_from_slice(&chunk);
        }
        let props: Value = serde_json::from_slice(&buffer).ok()?;
        let limit = props
            .pointer("/default_generation_settings/n_ctx")
            .or_else(|| props.get("n_ctx"))?
            .as_u64()?;
        u32::try_from(limit).ok().filter(|v| *v > 0)
    }

    pub async fn complete(
        &self,
        client: &Client,
        messages: &[Value],
        mut update: impl FnMut(&str),
    ) -> Result<(String, Usage, Option<String>)> {
        let mut payload = json!({"model":self.model,"messages":messages,"temperature":self.temperature,
                               "max_tokens":self.max_tokens,"stream":true});
        if self.endpoint == CLOUD[0] {
            payload = json!({"model":self.model,"messages":messages,"stream":true,"max_completion_tokens":self.max_tokens,"stream_options":{"include_usage":true}});
        }
        if self.qwen() {
            payload["reasoning_budget_tokens"] = json!(self.reasoning.min(self.max_tokens / 2));
            payload["stream_options"] = json!({"include_usage":true});
        }
        let mut response = self
            .authorize(client.post(format!("{}/chat/completions", self.endpoint)))?
            .json(&payload)
            .send()
            .await
            .context("Нет связи с моделью. Проверьте сервер в настройках.")?;
        if !response.status().is_success() {
            let status = response.status();
            bail!("HTTP {status}");
        }
        let mut stream = Decoder::default();
        let mut received = 0usize;
        while let Some(chunk) = response
            .chunk()
            .await
            .context("Соединение с моделью прервано")?
        {
            received += chunk.len();
            ensure!(received <= 12 * 1024 * 1024, "Model response too large");
            if stream.push(&chunk, &mut update)? {
                break;
            }
        }
        stream.push(b"\n", &mut update)?;
        let usage = stream.usage.unwrap_or_else(|| Usage {
            prompt: estimate(messages),
            output: (stream.text.len() as u64).div_ceil(3),
            estimated: true,
        });
        let reported = stream.reported.take();
        Ok((stream.finish()?, usage, reported))
    }
}

pub fn estimate(messages: &[Value]) -> u64 {
    messages
        .iter()
        .map(|m| 6 + (m["content"].as_str().unwrap_or_default().len() as u64).div_ceil(3))
        .sum()
}
#[derive(Default, Clone, Copy, Serialize, Deserialize, Debug)]
pub struct Usage {
    pub prompt: u64,
    pub output: u64,
    pub estimated: bool,
}

#[derive(Default)]
struct Decoder {
    reported: Option<String>,
    usage: Option<Usage>,
    buf: Vec<u8>,
    text: String,
    ended: bool,
    truncated: bool,
}
impl Decoder {
    // Decode after complete records arrive. A TCP chunk can split a UTF-8 character.
    fn push(&mut self, bytes: &[u8], update: &mut impl FnMut(&str)) -> Result<bool> {
        self.buf.extend_from_slice(bytes);
        ensure!(
            self.buf.len() <= 2_000_000 && self.text.len() <= 1_000_000,
            "Слишком длинный ответ"
        );
        while let Some(n) = self.buf.iter().position(|&b| b == b'\n') {
            let record: Vec<u8> = self.buf.drain(..=n).collect();
            let line = std::str::from_utf8(&record)?.trim();
            if line.is_empty()
                || line.starts_with([':', '#'])
                || line.starts_with("event:")
                || line.starts_with("id:")
            {
                continue;
            }
            let line = line.strip_prefix("data:").unwrap_or(line).trim();
            if line == "[DONE]" {
                self.ended = true;
                return Ok(true);
            }
            let data: Value =
                serde_json::from_str(line).context("Ожидался поток OpenAI Chat Completions")?;
            if self.reported.is_none()
                && let Some(id) = data["model"].as_str().map(str::trim)
                && !id.is_empty()
            {
                let label = if id.starts_with('/') || id.contains('\\') {
                    id.rsplit(['/', '\\']).next().unwrap_or(id)
                } else {
                    id
                };
                self.reported = Some(label.chars().take(300).collect());
            }
            if let Some(error) = data.get("error") {
                if error["code"] == 503 {
                    bail!(
                        "Сервер модели остановился. Проверьте нагрузку на компьютер и подключитесь заново."
                    );
                }
                bail!("Сервер модели вернул ошибку")
            }
            if let (Some(prompt), Some(output)) = (
                data["usage"]["prompt_tokens"].as_u64(),
                data["usage"]["completion_tokens"].as_u64(),
            ) {
                self.usage = Some(Usage {
                    prompt,
                    output,
                    estimated: false,
                })
            }
            let choice = &data["choices"][0];
            if choice["finish_reason"].is_string() || choice["message"].is_object() {
                self.ended = true;
            }
            if choice["finish_reason"] == "length" {
                self.truncated = true;
            }
            if let Some(delta) = choice["delta"]["content"]
                .as_str()
                .or_else(|| choice["message"]["content"].as_str())
            {
                self.text.push_str(delta);
                if !delta.is_empty() {
                    update(&self.text);
                }
            }
        }
        Ok(false)
    }
    fn finish(self) -> Result<String> {
        ensure!(
            self.ended,
            "Поток прервался до конца ответа. Попробуйте ещё раз."
        );
        let answer = visible(&self.text);
        ensure!(
            !answer.is_empty(),
            "Модель не вернула текст. Увеличьте лимит ответа или уменьшите бюджет рассуждений."
        );
        if self.truncated {
            ensure!(
                !answer.starts_with(['{', '`']),
                "Не хватило токенов для кода. Увеличьте лимит ответа."
            );
            return Ok(format!("{answer}\n\n*Достигнут лимит ответа.*"));
        }
        Ok(answer.to_string())
    }
}

pub fn visible(raw: &str) -> &str {
    let t = raw.trim_start();
    if t.starts_with("<think>") || "<think>".starts_with(t) {
        t.split_once("</think>").map_or("", |(_, s)| s.trim_start())
    } else {
        t
    }
}

pub fn launcher() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    [home.join(".local/bin/qwen4")]
        .into_iter()
        .find(|p| p.is_file())
}

pub async fn driver(action: &str) -> Result<()> {
    ensure!(matches!(action, "up" | "down"), "Неверная команда");
    let bin = launcher().context("Драйвер qwen4 не найден")?;
    let mut command = tokio::process::Command::new(&bin);
    command
        .current_dir(bin.parent().unwrap())
        .arg(action)
        .env_remove("EARAI_API_KEY");
    let mut result = command.output().await?;
    if action == "up"
        && !result.status.success()
        && String::from_utf8_lossy(&result.stderr).contains("no context of the ladder fits")
    {
        result = command.args(["--ctx", "16384"]).output().await?;
    }
    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr);
        if stderr.contains("no context of the ladder fits")
            || stderr.contains("cannot run the model at all")
        {
            bail!(
                "Сейчас недостаточно свободной памяти для Qwen4. Закройте тяжёлые приложения или выберите другую модель."
            );
        }
        let stdout = String::from_utf8_lossy(&result.stdout);
        let last = if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        };
        bail!(
            "Драйвер Qwen4: {}",
            &last[last.ceil_char_boundary(last.len().saturating_sub(900))..]
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_sse() -> Result<()> {
        let mut s = Decoder::default();
        for b in "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"h\"}}]}\r\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"Привет 🦀\"}}]}\n\ndata: [DONE]\n".bytes(){
            s.push(&[b],&mut |_|())?;
        }
        assert_eq!(s.finish()?, "Привет 🦀");
        assert_eq!(visible("<think>secret</think> hello"), "hello");
        Ok(())
    }
    #[test]
    fn stream_usage_record() -> Result<()> {
        let mut d = Decoder::default();
        d.push(
            b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":100,\"completion_tokens\":17}}\n",
            &mut |_| (),
        )?;
        let usage = d.usage.unwrap();
        assert_eq!(usage.prompt + usage.output, 117);
        assert!(!usage.estimated);
        Ok(())
    }
    #[test]
    fn loopback_only() {
        for ep in [
            "https://example.com",
            "http://127.0.0.1@example.com",
            "http://localhost.evil.com",
            "file:///tmp/test",
        ] {
            assert!(
                Settings {
                    endpoint: ep.into(),
                    ..Default::default()
                }
                .check()
                .is_err()
            );
        }
    }
}
