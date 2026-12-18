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
fn default_background_work() -> bool {
    false
}

fn default_auto_resume() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub endpoint: String,
    pub custom_provider: bool,
    pub model: String,
    pub max_tokens: u32,
    pub context_limit: u32,
    pub reasoning: u32,
    #[serde(default)]
    pub effort: String,
    #[serde(default = "default_auto_resume")]
    pub auto_resume: bool,
    #[serde(default = "default_auto_resume")]
    pub context_auto: bool,
    #[serde(default = "default_background_work")]
    pub background_work: bool,
    pub temperature: f32,
    pub theme: String,
    pub layout: String,
    pub language: String,
    pub compact: bool,
    pub memory: bool,
    pub protect_tests: bool,
    pub runtime: String,
    pub reviewers: u8,
    #[serde(default)]
    pub step_limit: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_channel: Option<String>,
    pub permit_commands: bool,
    #[serde(skip)]
    pub key: Option<String>,
    pub mode: String,
    #[serde(skip)]
    pub allow_shell: bool,
    #[serde(skip)]
    pub autonomous: bool,
    #[serde(skip)]
    pub long_task: bool,
    #[serde(skip)]
    pub show_project_file: bool,
    #[serde(skip)]
    pub desktop: Option<std::sync::Arc<crate::computer::Session>>,
    #[serde(skip)]
    pub(crate) suggest_theme: bool,
    #[serde(skip)]
    pub web_scope: Option<String>,
    #[serde(skip)]
    pub turn_budget: Option<std::sync::Arc<std::sync::atomic::AtomicU64>>,
    #[serde(skip)]
    pub allow_untested: bool,
    #[serde(skip)]
    pub browser: Option<std::sync::Arc<crate::browser::Browser>>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            endpoint: LOCAL.into(),
            custom_provider: false,
            model: "qwen4-35b".into(),
            max_tokens: 3072,
            context_limit: 16384,
            reasoning: 32,
            effort: "off".into(),
            auto_resume: true,
            context_auto: true,
            background_work: false,
            temperature: 0.2,
            layout: "classic".into(),
            theme: "dark".into(),
            language: "ru".into(),
            compact: true,
            memory: true,
            protect_tests: true,
            runtime: "auto".into(),
            reviewers: 0,
            step_limit: 32,
            update_channel: None,
            permit_commands: true,
            key: None,
            allow_shell: true,
            autonomous: false,
            long_task: false,
            web_scope: None,
            show_project_file: false,
            desktop: None,
            suggest_theme: false,
            browser: None,
            turn_budget: None,
            allow_untested: false,
            mode: "agent".into(),
        }
    }
}
fn private_host(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    if h.eq_ignore_ascii_case("localhost") || h.ends_with(".local") {
        return true;
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                let o = v4.octets();
                v4.is_loopback()
                    || v4.is_private()
                    || (o[0] == 169 && o[1] == 254)
                    || (o[0] == 100 && (64..=127).contains(&o[1]))
            }
            std::net::IpAddr::V6(v6) => {
                let s = v6.segments()[0];
                v6.is_loopback() || (s & 0xfe00) == 0xfc00 || (s & 0xffc0) == 0xfe80
            }
        };
    }
    false
}

/// Only the executor loop retains a negotiated request format. Never store
/// this in a profile or reuse it across turns, providers or models.
#[derive(Default)]
pub struct TurnProtocol {
    reduced: bool,
    pub(crate) omit_schema: bool,
    strict_text: bool,
    pub linked: bool,
    pub commentary: Option<String>,
    pub analysis: Option<crate::agent::Events>,
    pub(crate) timing: Option<std::sync::Arc<crate::agent::TurnTiming>>,
}

fn reduce_payload(payload: &mut Value) {
    if let Some(fields) = payload.as_object_mut() {
        for key in [
            "stream_options",
            "reasoning_budget_tokens",
            "tools",
            "tool_choice",
            "parallel_tool_calls",
            "reasoning",
            "reasoning_effort",
        ] {
            fields.remove(key);
        }
    }
}

impl Settings {
    pub fn check(&mut self) -> Result<()> {
        ensure!(
            matches!(
                self.update_channel.as_deref(),
                None | Some("stable" | "beta")
            ),
            "Unknown update channel"
        );
        if self.step_limit == 0 {
            self.step_limit = 32;
        }
        ensure!(
            (6..=120).contains(&self.step_limit),
            "Проверьте лимит шагов агента"
        );
        let mut url = Url::parse(self.endpoint.trim()).context("Неверный адрес сервера")?;
        if url.path() == "/" {
            url.set_path("/v1");
        }
        let known = CLOUD.contains(&url.as_str().trim_end_matches('/'));
        let local =
            matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(private_host);
        let custom =
            self.custom_provider && crate::provider::custom_endpoint(&url) && !known && !local;
        ensure!(
            (known || local || custom)
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "Выберите провайдера, локальный HTTP-адрес или сохраните свой HTTPS-провайдер"
        );
        self.custom_provider = custom;
        self.endpoint = url.as_str().trim_end_matches('/').into();
        ensure!(
            matches!(self.language.as_str(), "ru" | "en"),
            "Unsupported language"
        );
        ensure!(
            matches!(self.layout.as_str(), "classic" | "editor" | "black"),
            "Unknown workspace layout"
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
        if self.effort.is_empty() {
            self.effort = "off".into();
        }
        ensure!(
            matches!(
                self.effort.as_str(),
                "off" | "low" | "medium" | "high" | "xhigh" | "max"
            ),
            "Проверьте режим размышления"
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
    fn apply_driver_options(&self, payload: &mut Value, output: u32) {
        if !self.qwen() {
            return;
        }
        // The bundled template can still generate a long preamble with a
        // numeric budget of zero. Explicitly select its non-thinking mode.
        if self.reasoning == 0 {
            payload["reasoning_effort"] = json!("none");
        }
        payload["reasoning_budget_tokens"] = json!(self.reasoning.min(output / 2));
        payload["stream_options"] = json!({"include_usage": true});
    }
    pub fn cloud(&self) -> bool {
        self.custom_provider || CLOUD.contains(&self.endpoint.as_str())
    }
    fn transport<'a>(&self, local_or_preset: &'a Client) -> Result<&'a Client> {
        if self.custom_provider {
            crate::provider::client(&self.endpoint)
        } else {
            Ok(local_or_preset)
        }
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
    pub async fn models(&self, client: &Client) -> Result<Vec<ModelInfo>> {
        let client = self.transport(client)?;
        let response = self
            .authorize(client.get(format!("{}/models", self.endpoint)))?
            .timeout(Duration::from_secs(4))
            .send()
            .await
            .context("Сервер модели недоступен")?;
        if !self.qwen()
            && (!self.cloud() || self.custom_provider)
            && matches!(response.status().as_u16(), 404 | 405 | 501)
        {
            // Some compatible servers implement only chat/completions.
            // Report discovery separately, never invent an online model.
            return Ok(Vec::new());
        }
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
        ensure!(
            data["data"].as_array().is_some(),
            "Сервер не вернул список моделей"
        );
        let models = parse_models(&data);
        ensure!(!models.is_empty(), "Нет загруженных моделей");
        Ok(models)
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
        if !response.status().is_success() {
            return None;
        }
        let props: Value = serde_json::from_slice(&buffer).ok()?;
        let limit = props
            .pointer("/default_generation_settings/n_ctx")
            .or_else(|| props.get("n_ctx"))?
            .as_u64()?;
        u32::try_from(limit).ok().filter(|v| *v >= 1024)
    }

    pub fn input_budget(&self) -> u64 {
        (self.context_limit - self.max_tokens.min(self.context_limit / 2)) as u64
    }

    pub async fn complete(
        &self,
        client: &Client,
        messages: &[Value],
        allow_tools: bool,
        update: impl FnMut(&str),
    ) -> Result<(String, Usage, Option<String>)> {
        self.complete_in_turn(
            client,
            messages,
            allow_tools,
            &mut TurnProtocol::default(),
            update,
        )
        .await
    }

    /// Verifier replies cannot rely on a partial or abnormal completion
    /// and must not negotiate or execute tools.
    pub(crate) async fn complete_strict_text(
        &self,
        client: &Client,
        messages: &[Value],
    ) -> Result<(String, Usage, Option<String>)> {
        self.complete_in_turn(
            client,
            messages,
            false,
            &mut TurnProtocol {
                strict_text: true,
                ..Default::default()
            },
            |_| {},
        )
        .await
    }

    pub async fn complete_in_turn(
        &self,
        client: &Client,
        messages: &[Value],
        allow_tools: bool,
        protocol: &mut TurnProtocol,
        update: impl FnMut(&str),
    ) -> Result<(String, Usage, Option<String>)> {
        self.complete_in_turn_inner(client, messages, allow_tools, protocol, update, 2)
            .await
    }

    async fn complete_in_turn_inner(
        &self,
        client: &Client,
        messages: &[Value],
        allow_tools: bool,
        protocol: &mut TurnProtocol,
        mut update: impl FnMut(&str),
        retries_left: u32,
    ) -> Result<(String, Usage, Option<String>)> {
        let client = self.transport(client)?;
        let remaining = u64::from(self.context_limit).saturating_sub(estimate(messages));
        ensure!(
            remaining >= 32,
            "Мало места в контексте. Сократите вложения или запрос."
        );
        let output = remaining.min(self.max_tokens as u64) as u32;
        let mut payload = json!({"model":self.model,"messages":messages,"temperature":self.temperature,
                               "max_tokens":output,"stream":true});
        if self.endpoint == CLOUD[0] {
            payload = json!({"model":self.model,"messages":messages,"stream":true,"max_completion_tokens":output,"stream_options":{"include_usage":true}});
        }
        self.apply_driver_options(&mut payload, output);
        if matches!(
            self.effort.as_str(),
            "low" | "medium" | "high" | "xhigh" | "max"
        ) {
            if self.endpoint == CLOUD[2] {
                payload["reasoning"] = if self.effort == "max" {
                    json!({"max_tokens": (self.max_tokens * 8).clamp(4096, 32768), "exclude": true})
                } else {
                    json!({"effort": self.effort, "exclude": true})
                };
            } else if self.endpoint == CLOUD[0]
                && ["o1", "o3", "o4", "gpt-5"]
                    .iter()
                    .any(|p| self.model.starts_with(p))
            {
                payload["reasoning_effort"] =
                    json!(if matches!(self.effort.as_str(), "max" | "xhigh") {
                        "high"
                    } else {
                        self.effort.as_str()
                    });
            }
        }
        // Native function calling everywhere except the bundled
        // text-protocol driver endpoint. A server that rejects `tools`
        // gets one retry with the compact JSON protocol, not a failure.
        let schema = (!protocol.reduced && !protocol.omit_schema && allow_tools && self.endpoint != LOCAL)
            .then(|| {
                let mut schema=tool_schema(!self.cloud(), self.show_project_file);
                if self.desktop.is_some() && self.mode=="agent" {
                    schema.as_array_mut().unwrap().push(json!({"type":"function","function":{
                        "name":"computer","description":"Inspect the owner-selected app, press one inspected control, or insert at a TextEdit cursor. Explicit approval each time.",
                        "parameters":{"type":"object","properties":{"action":{"type":"string","enum":["inspect","press","insert"]},"target":{"type":"string"},"text":{"type":"string"}},"required":["action"],"additionalProperties":false}
                    }}));
                }
                if self.suggest_theme {
                    schema.as_array_mut().unwrap().push(json!({"type":"function","function":{
                        "name":"suggest_preference","description":"Ask the owner to approve a change to EarCode's theme. No other settings.",
                        "parameters":{"type":"object","properties":{"theme":{"type":"string","enum":["light","dark"]}},"required":["theme"],"additionalProperties":false}
                    }}));
                }
                if self.mode=="agent" {
                    schema.as_array_mut().unwrap().push(json!({"type":"function","function":{
                        "name":"team_status","description":"List helper IDs, readiness and linked agents' turn IDs and reserved files.",
                        "parameters":{"type":"object","properties":{},"additionalProperties":false}
                    }}));
                }
                if protocol.linked {
                    schema.as_array_mut().unwrap().push(json!({"type":"function","function":{
                        "name":"share","description":"Queue a brief note to other linked active project agents. No secrets.",
                        "parameters":{"type":"object","properties":{"text":{"type":"string"},"to":{"type":"string","description":"Exact active turn ID from team_status. Omit to broadcast."}},"required":["text"],"additionalProperties":false}
                    }}));
                }
                schema
            });
        let native_tools = schema.as_ref().is_some_and(|tools| {
            let cost = (tools.to_string().len() as u64).div_ceil(3);
            cost + u64::from(output) + 64 <= remaining
        });
        if native_tools {
            payload["tools"] = schema.unwrap();
            payload["tool_choice"] = json!("auto");
            payload["parallel_tool_calls"] = json!(false);
        }
        if protocol.reduced {
            reduce_payload(&mut payload);
        }
        let mut payload = if self.cloud() {
            cloud_body(&payload)?
        } else {
            payload
        };
        // Transient provider failures (429/5xx, dropped connections)
        // retry with backoff so a long agent run survives a blip
        // instead of dying mid-task. The 400/422 strip-retry for
        // unsupported payload fields stays a separate one-shot path.
        let mut stripped = protocol.reduced;
        let mut attempt = 0u32;
        let mut response = loop {
            // Reserve the full output allowance before each HTTP attempt.
            // All helpers and reviewers share this counter, including cancelled calls.
            if let Some(budget) = &self.turn_budget {
                use std::sync::atomic::Ordering;
                let cost = estimate(messages)
                    + u64::from(output)
                    + payload
                        .get("tools")
                        .map_or(0, |v| v.to_string().len() as u64 / 3);
                ensure!(
                    budget
                        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n
                            .checked_sub(cost))
                        .is_ok(),
                    "Team token budget exhausted. Review progress and start a new turn."
                );
            }
            let sent = self
                .authorize(client.post(format!("{}/chat/completions", self.endpoint)))?
                .json(&payload)
                .send()
                .await;
            let response = match sent {
                Ok(r) => r,
                Err(e) => {
                    // Local model servers restart/swaps take minutes:
                    // loopback endpoints get a long retry budget instead
                    // of killing the turn on first refusal.
                    let local = Url::parse(&self.endpoint).ok().is_some_and(|u| {
                        u.host_str().is_some_and(|name| {
                            name == "localhost"
                                || name
                                    .trim_matches(['[', ']'])
                                    .parse::<std::net::IpAddr>()
                                    .is_ok_and(|ip| ip.is_loopback())
                        })
                    });
                    let budget = if local { 8 } else { 2 };
                    if attempt < budget && (e.is_connect() || e.is_timeout()) {
                        attempt += 1;
                        let delays = [2u64, 5, 10, 20, 40, 60, 60, 60];
                        let delay = delays[(attempt.min(8) - 1) as usize];
                        if let Some(tx) = &protocol.analysis {
                            crate::agent::emit(
                                tx,
                                json!({"event":"retry","reason":"connect","delay":delay,"attempt":attempt,"budget":budget}),
                            );
                        }
                        tokio::time::sleep(Duration::from_secs(delay)).await;
                        continue;
                    }
                    return Err(e).context("Нет связи с моделью. Проверьте сервер в настройках.");
                }
            };
            if response.status().is_success() {
                protocol.reduced = stripped;
                break response;
            }
            if matches!(response.status().as_u16(), 400 | 413 | 422) {
                // Inspect only bounded provider error JSON. Never log or
                // forward a server echo of the prompt or credentials.
                let mut body = Vec::new();
                let mut response = response;
                let status = response.status();
                while let Ok(Some(chunk)) = response.chunk().await {
                    if body.len() + chunk.len() > 16384 {
                        break;
                    }
                    body.extend_from_slice(&chunk);
                }
                if context_error(&body) {
                    return Err(WindowExceeded.into());
                }
                if !stripped
                    && matches!(status.as_u16(), 400 | 422)
                    && (native_tools
                        || payload.get("reasoning").is_some()
                        || payload.get("reasoning_effort").is_some()
                        || payload.get("stream_options").is_some()
                        || self.qwen())
                {
                    stripped = true;
                    reduce_payload(&mut payload);
                    payload = if self.cloud() {
                        cloud_body(&payload)?
                    } else {
                        payload
                    };
                    continue;
                }
                bail!("HTTP {status}");
            }
            let status = response.status().as_u16();
            const HTTP_RETRY_BUDGET: u32 = 2;
            if matches!(status, 408 | 429 | 500 | 502 | 503 | 504) && attempt < HTTP_RETRY_BUDGET {
                let retry_after = response
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .unwrap_or(0)
                    .min(60);
                attempt += 1;
                let delay = (1u64 << attempt).max(retry_after);
                if let Some(tx) = &protocol.analysis {
                    crate::agent::emit(
                        tx,
                        json!({"event":"retry","reason":"http","status":status,"delay":delay,"attempt":attempt,"budget":HTTP_RETRY_BUDGET}),
                    );
                }
                tokio::time::sleep(Duration::from_secs(delay)).await;
                continue;
            }
            bail!("HTTP {}", response.status());
        };
        let mut stream = Decoder {
            tools_enabled: allow_tools,
            document: response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.split(';').next())
                .filter(|v| v.trim().eq_ignore_ascii_case("application/json"))
                .map(|_| Vec::new()),
            ..Default::default()
        };
        let mut received = 0usize;
        let mut last_analysis = None;
        while let Some(chunk) = match response.chunk().await {
            Ok(Some(chunk)) => Some(chunk),
            Ok(None) => None,
            Err(e) => {
                // A partial proposal has no effect until Decoder::finish.
                // Discard it completely before retrying this one inference.
                if !stream.ended && retries_left > 0 {
                    if !stream.text.is_empty() {
                        update("");
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    return Box::pin(self.complete_in_turn_inner(
                        client,
                        messages,
                        allow_tools,
                        protocol,
                        update,
                        retries_left - 1,
                    ))
                    .await;
                }
                return Err(e).context("Соединение с моделью прервано");
            }
        } {
            if received == 0
                && !chunk.is_empty()
                && let (Some(timing), Some(tx)) = (&protocol.timing, &protocol.analysis)
            {
                timing.mark(tx, crate::agent::TimingPhase::ProviderFirstBytes);
            }
            received += chunk.len();
            ensure!(received <= 12 * 1024 * 1024, "Model response too large");
            let done = stream.push_body(&chunk, &mut update)?;
            if let Some(tx) = &protocol.analysis
                && (done
                    || last_analysis.is_none_or(|t: std::time::Instant| {
                        t.elapsed() >= Duration::from_millis(150)
                    }))
                && let Some(note) = stream.analysis_text()
            {
                crate::agent::emit(tx, json!({"event":"analysis","text":note}));
                last_analysis = Some(std::time::Instant::now());
            }
            if done {
                break;
            }
        }
        stream.end_body(&mut update)?;
        if !stream.ended && retries_left > 0 {
            if !stream.text.is_empty() {
                update("");
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            return Box::pin(self.complete_in_turn_inner(
                client,
                messages,
                allow_tools,
                protocol,
                update,
                retries_left - 1,
            ))
            .await;
        }
        let usage = stream.usage.unwrap_or_else(|| Usage {
            prompt: estimate(messages),
            output: (stream.text.len() as u64).div_ceil(3),
            estimated: true,
        });
        if (allow_tools || protocol.strict_text) && stream.truncated && stream.ended {
            return Err(OutputLimit(usage).into());
        }
        let abnormal_finish = stream.has_abnormal_finish();
        if protocol.strict_text {
            ensure!(
                !abnormal_finish && stream.tools.is_empty(),
                "Model did not produce a normally completed text verdict"
            );
        }
        if abnormal_finish
            && stream.tool_finish
            && !stream.abnormal_finish
            && allow_tools
            && !stream.tools.is_empty()
        {
            // Keep the established format-repair path for malformed native calls.
            protocol.reduced = true;
            return Err(InvalidProposal(usage).into());
        }
        ensure!(
            !abnormal_finish,
            "Модель не завершила ответ. Показанный текст может быть неполным."
        );
        let reported = stream.reported.take();
        let has_tools = !stream.tools.is_empty();
        let visible_text = visible(&stream.text).trim();
        let empty = visible_text.is_empty();
        protocol.commentary = (has_tools && !empty && stream.ended && !stream.truncated)
            .then(|| crate::workspace::clip(visible_text, 1600).to_string());
        match stream.finish() {
            Ok(text) => Ok((text, usage, reported)),
            Err(_) if allow_tools && (has_tools || empty) => {
                protocol.reduced = true;
                Err(InvalidProposal(usage).into())
            }
            Err(e) => Err(e),
        }
    }
}

#[derive(Debug)]
pub struct InvalidProposal(pub Usage);
impl std::fmt::Display for InvalidProposal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Model returned an empty or invalid tool response. No action ran.")
    }
}
impl std::error::Error for InvalidProposal {}

/// OpenAI-style function schema mirroring the compact JSON tool kinds,
/// so servers with native tool calling can return structured calls
/// (assembled by Decoder into the same {"tool": ...} object).
fn tool_schema(consult: bool, show_file: bool) -> Value {
    let f = |name: &str, description: &str, properties: Value, required: &[&str]| {
        json!({"type": "function", "function": {"name": name, "description": description,
            "parameters": {"type": "object", "properties": properties, "required": required, "additionalProperties": true}}})
    };
    let mut value = json!([
        f(
            "read",
            "Read a project file, optionally from a line with count lines.",
            json!({"path": {"type": "string"}, "line": {"type": "integer"}, "count": {"type": "integer"}}),
            &["path"]
        ),
        f(
            "search",
            "Search project files for text.",
            json!({"query": {"type": "string"}}),
            &["query"]
        ),
        f(
            "list",
            "List project files under a path.",
            json!({"path": {"type": "string"}}),
            &[]
        ),
        f(
            "plan",
            "Record or update the task plan.",
            json!({"items": {"type": "array", "items": {"type": "string"}}, "done": {"type": "integer"}}),
            &["items"]
        ),
        f(
            "edit",
            "Replace an exact substring in a file.",
            json!({"path": {"type": "string"}, "old": {"type": "string"}, "new": {"type": "string"}}),
            &["path", "old", "new"]
        ),
        f(
            "write",
            "Write a whole new file.",
            json!({"path": {"type": "string"}, "content": {"type": "string"}}),
            &["path", "content"]
        ),
        f(
            "run",
            "Run a shell command in an offline container. Select python, node or rust for this command when the project contains multiple languages; omit runtime to use the project default.",
            json!({"command": {"type": "string"}, "runtime": {"type": "string", "enum": ["auto", "python", "node", "rust"]}}),
            &["command"]
        ),
        f(
            "git",
            "Read-only git inspection of the original repository (shadow edits excluded until applied): status, diff, log or branch.",
            json!({"action": {"type": "string", "enum": ["status", "diff", "log", "branch"]}}),
            &["action"]
        ),
        f(
            "doctor",
            "Report available Lab runtimes, container images and whether locked dependencies are prepared.",
            json!({}),
            &[]
        ),
        f(
            "prepare",
            "Build the locked dependency image for a runtime (downloads packages; always requires owner approval).",
            json!({"runtime": {"type": "string", "enum": ["auto", "python", "node", "rust"]}}),
            &[]
        ),
        f(
            "consult",
            "Ask a specialist consultant (architecture, security or tests) one focused question. Advisory only.",
            json!({"role": {"type": "string", "enum": ["architecture", "security", "tests"]}, "question": {"type": "string"}}),
            &["role", "question"]
        ),
        f(
            "delegate",
            "Launch a subagent (own context) for a focused subtask; it returns a summary you verify yourself. The implementation role edits and tests in a disposable copy and returns the applied diff with test evidence. Set await=false to run it in the background and collect the result later with await_delegate.",
            json!({"role": {"type": "string", "enum": ["explore", "architecture", "security", "tests", "implementation"]}, "task": {"type": "string"}, "await": {"type": "boolean"}}),
            &["role", "task"]
        ),
        f(
            "await_delegate",
            "Collect a background delegate job started with await=false by its id.",
            json!({"id": {"type": "string"}}),
            &["id"]
        ),
        f(
            "browser",
            "Operate EarCode's browser (audit/read/open/click/fill/select/hover/scroll/find/key/back/forward/reload/switch/new/close).",
            json!({"action": {"type": "string"}, "url": {"type": "string"}, "id": {"type": "integer"}, "tab": {"type": "integer"}, "text": {"type": "string"}, "dy": {"type": "integer"}, "key": {"type": "string"}}),
            &["action"]
        ),
    ]);
    if show_file {
        let actions = if cfg!(target_os = "macos") {
            json!(["editor", "finder"])
        } else {
            json!(["editor"])
        };
        value.as_array_mut().unwrap().push(f(
            "show_file","With owner approval, show a project file in EarCode at a line or select it in Finder.",
            json!({"action":{"type":"string","enum":actions},"path":{"type":"string"},"line":{"type":"integer","minimum":1}}),
            &["action","path"]));
    }
    if !consult {
        value
            .as_array_mut()
            .unwrap()
            .retain(|t| t["function"]["name"] != "consult");
    }
    value
}

/// High-confidence secret patterns in outbound text. Returns a kind
/// label only (never the matched value) so errors/logs stay clean.
fn token_pattern(text: &str) -> Option<&'static str> {
    if text.contains("-----BEGIN") && text.contains("PRIVATE KEY-----") {
        return Some("private key");
    }
    for p in ["sk-proj-", "sk-ant-", "github_pat_"] {
        if text.contains(p) {
            return Some("api key");
        }
    }
    let has_run = |needle: &str, min: usize, ok: fn(u8) -> bool| -> bool {
        let mut from = 0;
        while let Some(pos) = text[from..].find(needle) {
            let at = from + pos + needle.len();
            if text[at..].bytes().take_while(|b| ok(*b)).count() >= min {
                return true;
            }
            from = at;
        }
        false
    };
    if ["ghp_", "gho_", "ghs_", "ghu_", "ghr_"]
        .iter()
        .any(|p| has_run(p, 20, |b| b.is_ascii_alphanumeric()))
    {
        return Some("github token");
    }
    if ["sk_live_", "rk_live_", "glpat-", "AIza"].iter().any(|p| {
        has_run(p, 16, |b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')
        })
    }) {
        return Some("api key");
    }
    if has_run("sk-", 20, |b| {
        b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
    }) {
        return Some("api key");
    }
    if text.split("AKIA").skip(1).any(|rest| {
        rest.bytes()
            .take(16)
            .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
            && rest.len() >= 16
    }) {
        return Some("aws access key");
    }
    for p in ["xoxb-", "xoxp-", "xoxs-", "xoxa-"] {
        if text.contains(p) {
            return Some("slack token");
        }
    }
    if has_run("Bearer ", 16, |b| {
        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'=')
    }) {
        return Some("bearer token");
    }
    // JWT: two base64url segments starting with eyJ
    if text.contains(".eyJ") && text.contains("eyJ") {
        let mut segs = text.split('.');
        if segs
            .by_ref()
            .take(3)
            .filter(|s| s.starts_with("eyJ"))
            .count()
            >= 2
        {
            return Some("jwt");
        }
    }
    None
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Ord, PartialOrd)]
enum Disposition {
    Allowed,
    Redacted,
    Unknown,
    Blocked,
}

fn credential(name: &str) -> bool {
    let lower = name
        .trim()
        .trim_end_matches(':')
        .to_ascii_lowercase()
        .replace('-', "_");
    [
        "password",
        "passwd",
        "pwd",
        "client_secret",
        "clientsecret",
        "access_token",
        "accesstoken",
        "refresh_token",
        "refreshtoken",
        "api_key",
        "apikey",
        "secret",
        "token",
        "authorization",
        "private_key",
        "privatekey",
        "secretkey",
        "secret_key",
        "secret_access_key",
        "encryption_key",
        "signing_key",
        "master_key",
        "secretaccesskey",
        "encryptionkey",
        "signingkey",
        "masterkey",
        "auth_token",
        "authkey",
        "database_url",
    ]
    .iter()
    .any(|key| {
        lower == *key
            || lower
                .strip_suffix(key)
                .is_some_and(|prefix| prefix.ends_with('_'))
    })
}

fn reference(s: &str) -> bool {
    let identifier = |v: &str| {
        !v.is_empty()
            && v.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            && !v.as_bytes()[0].is_ascii_digit()
    };
    if let Some(var) = s.strip_prefix('$') {
        return identifier(
            var.strip_prefix('{')
                .and_then(|v| v.strip_suffix('}'))
                .unwrap_or(var),
        );
    }
    [
        "process.env.",
        "env.",
        "os.environ.",
        "import.meta.env.",
        "config.",
        "settings.",
        "secrets.",
        "self.",
    ]
    .iter()
    .any(|prefix| s.strip_prefix(prefix).is_some_and(identifier))
}

fn assigned(value: &str, structured: bool) -> Disposition {
    let value = value.trim_start();
    if value.is_empty() {
        return if structured {
            Disposition::Allowed
        } else {
            Disposition::Unknown
        };
    }
    let quoted = !structured && value.starts_with(['"', '\'', '`']);
    let v = if quoted {
        let quote = value.as_bytes()[0] as char;
        let Some((v, _)) = value[1..].split_once(quote) else {
            return Disposition::Unknown;
        };
        v
    } else if structured {
        value
    } else {
        value
            .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))
            .next()
            .unwrap_or_default()
    };
    if v.is_empty()
        || (!quoted && !structured && (reference(v) || matches!(v, "None" | "null" | "undefined")))
    {
        return Disposition::Allowed;
    }
    if matches!(v, "[REDACTED]" | "<redacted>" | "***" | "********") {
        return Disposition::Redacted;
    }
    Disposition::Blocked
}

fn classify_text(text: &str) -> Disposition {
    if token_pattern(text).is_some() {
        return Disposition::Blocked;
    }
    if text.contains("://")
        && text.split("://").skip(1).any(|rest| {
            let authority = rest
                .split(['/', '?', '#', ' ', '\n', '\t'])
                .next()
                .unwrap_or("");
            authority
                .rsplit_once('@')
                .is_some_and(|(user, _)| user.contains(':'))
        })
    {
        return Disposition::Blocked;
    }
    // Assignment-shaped credential values in prose/code are redacted
    // on egress (see redact_text), not blocked: real codebases are
    // full of fixture assignments that must not brick cloud turns.
    Disposition::Allowed
}

fn inspect_payload(v: &Value, depth: usize) -> Disposition {
    if depth > 48 {
        return Disposition::Unknown;
    }
    match v {
        Value::String(s) => {
            let value = s.trim();
            if value.starts_with(['{', '['])
                && let Ok(nested) = serde_json::from_str::<Value>(value)
            {
                return inspect_payload(&nested, depth + 1);
            }
            classify_text(s)
        }
        Value::Object(map) => map.iter().fold(Disposition::Allowed, |state, (key, val)| {
            let kind = Disposition::Allowed;
            state
                .max(classify_text(key))
                .max(kind)
                .max(inspect_payload(val, depth + 1))
        }),
        Value::Array(items) => items
            .iter()
            .map(|item| inspect_payload(item, depth + 1))
            .max()
            .unwrap_or(Disposition::Allowed),
        _ => Disposition::Allowed,
    }
}

fn assignment_span(raw: &str) -> (usize, usize, Disposition) {
    let mut disp = assigned(raw, false);
    let mut t = raw.trim_start();
    let mut lead = raw.len() - t.len();
    if let Some(stripped) = t.strip_prefix('>') {
        t = stripped.trim_start();
        lead = raw.len() - t.len();
    }
    // Empty first quoted segment followed by another literal on the
    // same line ("" "secret", "a" "b"): assigned() sees only the
    // empty head and allows it; the tail is the real value.
    if t.starts_with(['"', '\'', '`']) {
        let q = t.as_bytes()[0] as char;
        if t[1..].starts_with(q)
            && t[2..]
                .split('\n')
                .next()
                .is_some_and(|line| line.contains(q))
        {
            disp = Disposition::Blocked;
        }
    }
    let len = if t.starts_with(['"', '\'', '`']) {
        let q = t.as_bytes()[0] as char;
        let bytes = t.as_bytes();
        let mut i = 1;
        let mut end = t.len();
        while i < bytes.len() {
            if bytes[i] == b'\\' {
                i += 2;
                continue;
            }
            if bytes[i] == q as u8 {
                end = i + 1;
                break;
            }
            i += 1;
        }
        // Adjacent literal tails ("a" "b", "a"EXTRA) belong to the
        // same value: extend to end of the closing line. For
        // multi-line quoted values the span already ends at the
        // closing quote; only the tail on that line is added.
        let tail = t[end..].split('\n').next().unwrap_or("");
        if disp == Disposition::Blocked || disp == Disposition::Unknown || tail.trim().len() >= 4 {
            disp = Disposition::Blocked;
            end + t[end..].find('\n').unwrap_or(t.len() - end)
        } else {
            end
        }
    } else {
        // Benign first token (placeholder/reference/None) with a
        // secret-looking tail on the same line still redacts the
        // whole line (the span already runs to EOL here).
        if disp == Disposition::Allowed || disp == Disposition::Redacted {
            let tok_end = t.find(|c: char| c.is_whitespace()).unwrap_or(t.len());
            let tail = t[tok_end..].split('\n').next().unwrap_or("");
            if tail.trim().len() >= 4 {
                disp = Disposition::Blocked;
            }
        }
        // Unquoted values redact to end of line: multi-word
        // passphrases must not leak their tail words.
        t.find('\n').unwrap_or(t.len())
    };
    (lead, lead + len, disp)
}

/// Replace credential-assignment values with a placeholder. Only
/// spans classified Blocked by assigned() are touched; references,
/// placeholders and expressions pass through unchanged.
fn redact_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        let mut found: Option<(usize, usize)> = None;
        for (idx, _) in rest.match_indices([':', '=']) {
            if rest[idx + 1..].starts_with('=') && !rest[idx..].starts_with(":=") {
                continue;
            }
            let left = rest[..idx]
                .trim_end()
                .trim_end_matches(['"', '\'', '`', '\\', '=', ':'])
                .trim_end();
            let name = left
                .rsplit(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_' && ch != '-')
                .next()
                .unwrap_or("");
            if !credential(name) {
                continue;
            }
            let after = &rest[idx + 1..];
            let (vs, ve, disp) = assignment_span(after);
            let comparison = rest[idx..].starts_with("==") || rest[..idx].trim_end().ends_with('=');
            if comparison && !after.trim_start().starts_with(['"', '\'', '`']) {
                continue;
            }
            if (disp == Disposition::Blocked || disp == Disposition::Unknown) && ve > vs {
                found = Some((idx + 1 + vs, idx + 1 + ve));
                break;
            }
            if disp != Disposition::Blocked {
                // Benign first token (placeholder/reference/None) with
                // a secret-looking tail on the same line: redact the
                // whole span to end of line rather than leaking it.
                let tail = &after[ve..];
                let line_tail = tail.split('\n').next().unwrap_or("");
                if line_tail.trim().len() >= 4 {
                    found = Some((idx + 1 + vs, idx + 1 + ve + line_tail.len()));
                    break;
                }
            }
        }
        let Some((a, b)) = found else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..a]);
        out.push_str("[REDACTED]");
        rest = &rest[b..];
    }
    out
}

fn redact_payload(v: &Value) -> Value {
    fn inner(v: &Value, depth: usize) -> Value {
        match v {
            Value::String(s) => {
                if depth < 48 {
                    let trimmed = s.trim();
                    if (trimmed.starts_with('{') || trimmed.starts_with('['))
                        && let Ok(parsed) = serde_json::from_str::<Value>(s)
                    {
                        let red = inner(&parsed, depth + 1);
                        if red != parsed {
                            return Value::String(red.to_string());
                        }
                        return Value::String(s.clone());
                    }
                }
                Value::String(redact_text(s))
            }
            Value::Array(items) => {
                Value::Array(items.iter().map(|i| inner(i, depth + 1)).collect())
            }
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, val)| {
                        let new_val = if credential(k) {
                            match val {
                                Value::String(s) if assigned(s, true) == Disposition::Blocked => {
                                    Value::String("[REDACTED]".into())
                                }
                                Value::Null => Value::Null,
                                Value::String(s) => Value::String(redact_text(s)),
                                _ => Value::String("[REDACTED]".into()),
                            }
                        } else {
                            inner(val, depth + 1)
                        };
                        (redact_text(k), new_val)
                    })
                    .collect(),
            ),
            other => other.clone(),
        }
    }
    inner(v, 0)
}

fn cloud_body(payload: &Value) -> Result<Value> {
    // Hard token shapes still block. Assignment-shaped values are
    // redacted in the outbound copy so legitimate code/history
    // keeps flowing. Never send a matched substring to diagnostics.
    match inspect_payload(payload, 0) {
        Disposition::Blocked => {
            bail!("Cloud request blocked. Remove credentials or select a local model.")
        }
        Disposition::Unknown => {
            bail!("Cloud request blocked. Could not classify a credential field.")
        }
        _ => Ok(redact_payload(payload)),
    }
}

pub(crate) fn find_secret(s: &str) -> Option<&'static str> {
    token_pattern(s).or_else(|| (redact_text(s) != s).then_some("credential assignment"))
}

pub fn estimate(messages: &[Value]) -> u64 {
    messages
        .iter()
        .map(|m| 6 + (m["content"].as_str().unwrap_or_default().len() as u64).div_ceil(3))
        .sum()
}
#[derive(Clone, Serialize)]
pub struct ModelInfo {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trained: Option<u32>,
    pub source: &'static str,
}

fn context_value(v: &Value) -> Option<u32> {
    let n = v.as_u64().or_else(|| v.as_str()?.trim().parse().ok())?;
    u32::try_from(n).ok().filter(|n| *n >= 1024)
}

#[derive(Debug)]
pub struct WindowExceeded;
impl std::fmt::Display for WindowExceeded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Model context window exceeded. Reduce the prompt or attached files.")
    }
}
impl std::error::Error for WindowExceeded {}

fn context_error(body: &[u8]) -> bool {
    let Ok(data) = serde_json::from_slice::<Value>(body) else {
        return false;
    };
    let err = data.get("error").unwrap_or(&data);
    let reason = [
        err.as_str(),
        err["message"].as_str(),
        err["code"].as_str(),
        err["type"].as_str(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ")
    .to_lowercase();
    [
        "context_length_exceeded",
        "exceed_context_size_error",
        "maximum context length",
        "context window exceeded",
        "exceeds the available context",
        "prompt is too long",
        "input is too long",
        "exceeds the context window",
        "too many tokens for the context",
    ]
    .iter()
    .any(|pattern| reason.contains(pattern))
}

/// Parse an OpenAI-compatible /models payload, keeping per-model
/// context lengths where the provider reports them (OpenRouter
/// `context_length`, vLLM `max_model_len`, and variants).
/// Conservative built-in context sizes for well-known model families
/// whose /models payload carries no context field. Provider-reported
/// values always win; these only fill the gap.
fn known_context(id: &str) -> Option<u32> {
    let id = id.rsplit('/').next().unwrap_or(id).to_lowercase();
    [
        ("gpt-4o", 128_000),
        ("gpt-4-turbo", 128_000),
        ("gemini-1.5", 1_048_576),
        ("gemini-2.0", 1_048_576),
        ("gemini-2.5", 1_048_576),
        ("o1-mini", 128_000),
        ("o1-preview", 128_000),
        ("o1-", 200_000),
        ("o3-", 200_000),
    ]
    .iter()
    .find_map(|(prefix, ctx)| id.starts_with(prefix).then_some(*ctx))
}

fn parse_models(data: &Value) -> Vec<ModelInfo> {
    let Some(items) = data["data"].as_array() else {
        return vec![];
    };
    items
        .iter()
        .filter_map(|m| {
            let id = m["id"].as_str()?.to_string();
            if id.len() > 300 {
                return None;
            }
            // A loaded slot may be much smaller than the training window.
            // Never use a training limit as an active allocation.
            let runtime = [
                "/meta/n_ctx",
                "/n_ctx",
                "/loaded_context_length",
                "/max_model_len",
                "/config/n_ctx",
                "/context_size",
            ]
            .into_iter()
            .filter_map(|key| m.pointer(key).and_then(context_value))
            .min();
            let reported = [
                "/context_length",
                "/context_window",
                "/max_context_length",
                "/max_input_tokens",
                "/max_position_embeddings",
                "/config/max_position_embeddings",
                "/top_provider/context_length",
                "/limits/context_window",
                "/capabilities/limits/max_context_window_tokens",
            ]
            .into_iter()
            .find_map(|key| m.pointer(key).and_then(context_value));
            let trained = context_value(&m["meta"]["n_ctx_train"])
                .or_else(|| context_value(&m["n_ctx_train"]));
            let (context, source) = if runtime.is_some() {
                (runtime, "runtime")
            } else if reported.is_some() {
                (reported, "provider")
            } else if let Some(n) = known_context(&id) {
                (Some(n), "estimate")
            } else {
                (None, "unknown")
            };
            Some(ModelInfo {
                id,
                context,
                trained,
                source,
            })
        })
        .take(2000)
        .collect()
}

#[derive(Default, Clone, Copy, Serialize, Deserialize, Debug)]
pub struct Usage {
    pub prompt: u64,
    pub output: u64,
    pub estimated: bool,
}

#[derive(Debug)]
pub struct OutputLimit(pub Usage);
impl std::fmt::Display for OutputLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Не хватило токенов для кода. Увеличьте лимит ответа.")
    }
}
impl std::error::Error for OutputLimit {}

#[derive(Default)]
struct Decoder {
    document: Option<Vec<u8>>,
    analysis: String,
    reported: Option<String>,
    usage: Option<Usage>,
    buf: Vec<u8>,
    text: String,
    ended: bool,
    truncated: bool,
    abnormal_finish: bool,
    tool_finish: bool,
    // Native function calls streamed as fragments: index -> (name, arguments).
    tools: std::collections::BTreeMap<usize, (String, String)>,
    tools_enabled: bool,
}
impl Decoder {
    // Provider-supplied display data only. Never parse as tools or persist in chat history.
    fn analysis_text(&self) -> Option<&str> {
        let body = self
            .text
            .trim_start()
            .strip_prefix("<think>")
            .map(|t| t.split("</think>").next().unwrap_or(""))
            .unwrap_or(&self.analysis);
        let body = body.trim();
        (!body.is_empty())
            .then(|| &body[body.ceil_char_boundary(body.len().saturating_sub(8192))..])
    }
    // Some gateways ignore stream=true and return a complete JSON document.
    // Buffer only that framing; keep emitting SSE deltas immediately, even
    // if the gateway incorrectly labelled its event stream application/json.
    fn push_body(&mut self, bytes: &[u8], update: &mut impl FnMut(&str)) -> Result<bool> {
        if let Some(body) = &mut self.document {
            if !body.is_empty() || bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
                ensure!(
                    body.len() + bytes.len() <= 2_000_000,
                    "Слишком длинный ответ"
                );
                body.extend_from_slice(bytes);
                return Ok(false);
            }
            if bytes.iter().all(u8::is_ascii_whitespace) {
                return Ok(false);
            }
            self.document = None;
        }
        self.push(bytes, update)
    }
    fn end_body(&mut self, update: &mut impl FnMut(&str)) -> Result<()> {
        if let Some(body) = self.document.take().filter(|b| !b.is_empty()) {
            let value = serde_json::from_slice(&body)
                .context("Ожидался JSON-ответ OpenAI Chat Completions")?;
            self.record(value, update)?;
        } else {
            self.push(b"\n", update)?;
        }
        Ok(())
    }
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
            self.record(data, update)?;
        }
        Ok(false)
    }
    fn record(&mut self, data: Value, update: &mut impl FnMut(&str)) -> Result<()> {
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
        if let Some(note) = choice["delta"]["reasoning_content"]
            .as_str()
            .or_else(|| choice["delta"]["reasoning_summary"].as_str())
        {
            self.analysis.push_str(note);
            if self.analysis.len() > 8192 {
                self.analysis
                    .drain(..self.analysis.ceil_char_boundary(self.analysis.len() - 8192));
            }
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.ended = true;
            match reason {
                "stop" => (),
                "length" => self.truncated = true,
                "tool_calls" => self.tool_finish = true,
                _ => self.abnormal_finish = true,
            }
        } else if choice["message"].is_object() {
            self.ended = true;
        }
        if let Some(delta) = choice["delta"]["content"]
            .as_str()
            .or_else(|| choice["message"]["content"].as_str())
        {
            ensure!(
                self.text.len() + delta.len() <= 1_000_000,
                "Слишком длинный ответ"
            );
            self.text.push_str(delta);
            if !delta.is_empty() {
                update(&self.text);
            }
        }
        {
            let source = choice["delta"]["tool_calls"]
                .as_array()
                .filter(|a| !a.is_empty())
                .or_else(|| choice["message"]["tool_calls"].as_array());
            if let Some(calls) = source {
                for (slot, call) in calls.iter().enumerate() {
                    let entry = self
                        .tools
                        .entry(call["index"].as_u64().map_or(slot, |index| index as usize))
                        .or_default();
                    if let Some(name) = call["function"]["name"].as_str() {
                        // Fragments append; cumulative snapshots
                        // (longer, or exact repeat) replace; stale
                        // shorter snapshots are ignored.
                        if !name.is_empty()
                            && (entry.0.is_empty()
                                || name == entry.0
                                || (name.len() > entry.0.len()
                                    && name.starts_with(entry.0.as_str())))
                        {
                            entry.0 = name.to_string();
                        } else if !entry.0.starts_with(name) {
                            entry.0.push_str(name);
                        }
                    }
                    match &call["function"]["arguments"] {
                        Value::String(args) => {
                            let complete_object = serde_json::from_str::<Value>(&entry.1)
                                .is_ok_and(|v| v.is_object());
                            let snapshot = !args.is_empty()
                                && (entry.1.is_empty()
                                    || args == &entry.1
                                    || (args.len() > entry.1.len()
                                        && args.starts_with(entry.1.as_str())));
                            let replaces_object = complete_object
                                && !args.is_empty()
                                && serde_json::from_str::<Value>(args).is_ok_and(|v| v.is_object());
                            if snapshot || replaces_object {
                                entry.1 = args.clone();
                            } else if !complete_object && !entry.1.starts_with(args.as_str()) {
                                entry.1.push_str(args);
                            }
                        }
                        other @ (Value::Object(_) | Value::Array(_) | Value::Number(_)) => {
                            entry.1 = other.to_string()
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }
    fn has_abnormal_finish(&self) -> bool {
        self.abnormal_finish
            || (self.tool_finish
                && !(self.tools_enabled
                    && self.tools.len() == 1
                    && self.tools.values().next().is_some_and(|(name, args)| {
                        !name.is_empty()
                            && (args.trim().is_empty()
                                || serde_json::from_str::<Value>(args).is_ok_and(|v| v.is_object()))
                    })))
    }

    fn finish(self) -> Result<String> {
        ensure!(
            self.ended,
            "Поток прервался до конца ответа. Попробуйте ещё раз."
        );
        if self.tools_enabled
            && let Some((name, args)) = self.tools.values().find(|(name, _)| !name.is_empty())
        {
            ensure!(
                !self.truncated,
                "Не хватило токенов для кода. Увеличьте лимит ответа."
            );
            ensure!(
                self.tools.len() == 1,
                "Send exactly one tool call per response"
            );
            let mut v: Value = if args.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str::<Value>(args)
                    .ok()
                    .filter(|x| x.is_object())
                    .context("Модель вернула вызов инструмента в неверном формате.")?
            };
            v.as_object_mut()
                .unwrap()
                .insert("tool".into(), Value::String(name.clone()));
            return Ok(serde_json::to_string(&v)?);
        }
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
    #[tokio::test]
    async fn provider_http_backoff_is_visible_before_retry() -> Result<()> {
        use axum::{Router, http::StatusCode, response::IntoResponse, routing::post};
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        let calls = Arc::new(AtomicUsize::new(0));
        let observed = calls.clone();
        let server = Router::new().route(
            "/chat/completions",
            post(move || {
                let observed = observed.clone();
                async move {
                    if observed.fetch_add(1, Ordering::Relaxed) == 0 {
                        return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "3")], "")
                            .into_response();
                    }
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Ready.\"}}]}\n\ndata: [DONE]\n\n"
                        .into_response()
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let settings = Settings {
            endpoint: format!("http://{}", listener.local_addr()?),
            ..Default::default()
        };
        let server_task = tokio::spawn(async move { axum::serve(listener, server).await });
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let request_task = tokio::spawn(async move {
            let mut protocol = TurnProtocol {
                analysis: Some(tx),
                ..Default::default()
            };
            settings
                .complete_in_turn(
                    &Client::builder().no_proxy().build()?,
                    &[],
                    false,
                    &mut protocol,
                    |_| {},
                )
                .await
        });
        let line = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await?
            .context("missing retry event")??;
        let event: Value = serde_json::from_str(&line)?;
        assert_eq!(event["event"], "retry");
        assert_eq!(event["reason"], "http");
        assert_eq!(event["status"], 429);
        assert_eq!(event["attempt"], 1);
        assert_eq!(event["budget"], 2);
        assert_eq!(event["delay"], 3);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        let (answer, _, _) = tokio::time::timeout(Duration::from_secs(5), request_task).await???;
        assert_eq!(answer, "Ready.");
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        server_task.abort();
        Ok(())
    }

    #[test]
    fn explicit_no_thinking_is_local_and_optional() {
        let mut cfg = Settings {
            reasoning: 0,
            ..Settings::default()
        };
        let mut body = json!({"model":cfg.model});
        cfg.apply_driver_options(&mut body, 512);
        assert_eq!(body["reasoning_effort"], "none");
        reduce_payload(&mut body);
        assert_eq!(body, json!({"model":cfg.model}));
        cfg.reasoning = 24;
        cfg.apply_driver_options(&mut body, 512);
        assert!(body.get("reasoning_effort").is_none());
        assert_eq!(body["reasoning_budget_tokens"], 24);
        cfg.endpoint = CLOUD[0].to_string();
        cfg.reasoning = 0;
        let mut body = json!({});
        cfg.apply_driver_options(&mut body, 512);
        assert_eq!(body, json!({}));
    }

    #[test]
    fn agent_env_tools_exposed() -> Result<()> {
        let schema = tool_schema(true, false);
        let names: Vec<&str> = schema
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["function"]["name"].as_str().unwrap())
            .collect();
        for tool in ["git", "doctor", "prepare"] {
            assert!(names.contains(&tool), "missing tool {tool}");
        }
        let git = schema
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["function"]["name"] == "git")
            .unwrap();
        assert_eq!(git["function"]["parameters"]["required"], json!(["action"]));
        Ok(())
    }
    #[test]
    fn run_tool_exposes_per_command_runtime() -> Result<()> {
        let schema = tool_schema(true, false);
        let run = schema
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["function"]["name"] == "run")
            .context("run tool missing")?;
        assert_eq!(
            run["function"]["parameters"]["properties"]["runtime"]["enum"],
            json!(["auto", "python", "node", "rust"])
        );
        assert_eq!(
            run["function"]["parameters"]["required"],
            json!(["command"])
        );
        Ok(())
    }
    #[test]
    fn buffered_document_and_mislabelled_sse() -> Result<()> {
        let raw = br#"{
          "choices": [{"message":{"content":"Ready now."},"finish_reason":"stop"}],
          "usage": {"prompt_tokens": 5, "completion_tokens": 2}
        }"#;
        for size in [1, 7, raw.len()] {
            let mut d = Decoder {
                document: Some(Vec::new()),
                ..Default::default()
            };
            let mut emitted = vec![];
            for chunk in raw.chunks(size) {
                assert!(!d.push_body(chunk, &mut |v| emitted.push(v.to_owned()))?);
            }
            assert!(emitted.is_empty());
            d.end_body(&mut |v| emitted.push(v.to_owned()))?;
            assert_eq!(emitted, ["Ready now."]);
            assert_eq!(d.usage.unwrap().output, 2);
            assert_eq!(d.finish()?, "Ready now.");
        }
        let mut d = Decoder {
            document: Some(Vec::new()),
            ..Default::default()
        };
        let mut emitted = vec![];
        d.push_body(b"  ", &mut |_| {})?;
        d.push_body(
            b"data: {\"choices\":[{\"delta\":{\"content\":\"Ready now.\"}}]}\n\n",
            &mut |v| emitted.push(v.to_owned()),
        )?;
        assert_eq!(emitted, ["Ready now."]);
        assert!(d.push_body(b"data: [DONE]\n\n", &mut |_| {})?);
        d.end_body(&mut |_| {})?;
        assert_eq!(d.finish()?, "Ready now.");
        // A truncated JSON document may not expose a successful-looking prefix.
        let mut d = Decoder {
            document: Some(Vec::new()),
            ..Default::default()
        };
        d.push_body(&raw[..raw.len() - 1], &mut |_| {})?;
        assert!(
            d.end_body(&mut |_| panic!("partial document was displayed"))
                .is_err()
        );
        assert!(!d.ended);
        Ok(())
    }

    #[test]
    fn split_sse() -> Result<()> {
        let mut s = Decoder {
            tools_enabled: true,
            ..Default::default()
        };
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
    fn explicit_finish_preserves_legacy_decoder_controls() -> Result<()> {
        let native = json!({"tool_calls":[{"index":0,"function":{
            "name":"read","arguments":{"path":"fixture.txt"}
        }}]});
        for (delta, reason, tools, should_fail) in [
            (
                json!({"content":"Visible partial"}),
                Some("content_filter"),
                false,
                true,
            ),
            (
                json!({"content":"Normal answer"}),
                Some("stop"),
                false,
                false,
            ),
            (
                json!({"content":"Visible partial"}),
                Some("length"),
                false,
                false,
            ),
            (json!({"content":"Normal answer"}), None, false, false),
            (native.clone(), Some("tool_calls"), true, false),
            (native, Some("tool_calls"), false, true),
            (
                json!({"content":"No tool present"}),
                Some("tool_calls"),
                true,
                true,
            ),
        ] {
            let mut decoder = Decoder {
                tools_enabled: tools,
                ..Decoder::default()
            };
            let record = json!({"choices":[{"delta":delta,"finish_reason":reason}]});
            decoder.push(
                format!("data: {record}\n\ndata: [DONE]\n\n").as_bytes(),
                &mut |_| (),
            )?;
            assert_eq!(decoder.has_abnormal_finish(), should_fail);
            if !should_fail && tools {
                let action: Value = serde_json::from_str(&decoder.finish()?)?;
                assert_eq!(action, json!({"tool":"read","path":"fixture.txt"}));
            } else if reason == Some("length") {
                assert!(decoder.finish()?.contains("Достигнут лимит ответа"));
            }
        }
        Ok(())
    }

    #[test]
    fn decoder_assembles_native_tool_calls() -> Result<()> {
        let mut s = Decoder {
            tools_enabled: true,
            ..Default::default()
        };
        for line in [
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"re\",\"arguments\":\"\"}}]}}]}",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":\"ad\",\"arguments\":\"{\\\"path\\\":\\\"\"}}]}}]}",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"a.rs\\\",\\\"line\\\":1}\"}}]}}]}",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}",
            "data: [DONE]",
        ] {
            s.push(line.as_bytes(), &mut |_| ())?;
            s.push(b"\n", &mut |_| ())?;
        }
        let v: Value = serde_json::from_str(&s.finish()?)?;
        assert_eq!(v["tool"], "read");
        assert_eq!(v["path"], "a.rs");
        assert_eq!(v["line"], 1);
        Ok(())
    }
    #[test]
    fn decoder_tool_calls_object_args() -> Result<()> {
        let mut s = Decoder {
            tools_enabled: true,
            ..Default::default()
        };
        s.push(
            b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":\"read\",\"arguments\":{\"path\":\"b.rs\"}}}]}}]}\n",
            &mut |_| (),
        )?;
        s.push(
            b"data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n",
            &mut |_| (),
        )?;
        let v: Value = serde_json::from_str(&s.finish()?)?;
        assert_eq!(v["tool"], "read");
        assert_eq!(v["path"], "b.rs");
        Ok(())
    }
    #[test]
    fn decoder_tool_calls_truncated_never_executes() {
        let mut s = Decoder {
            tools_enabled: true,
            ..Default::default()
        };
        let _ = s.push(
            b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":\"run\",\"arguments\":\"{\\\"command\\\":\\\"ls\\\"}\"}}]},\"finish_reason\":\"length\"}]}\n",
            &mut |_| (),
        );
        assert!(s.finish().is_err());
    }
    #[test]
    fn decoder_tool_calls_duplicate_snapshot() -> Result<()> {
        let mut s = Decoder {
            tools_enabled: true,
            ..Default::default()
        };
        s.tools_enabled = true;
        for _ in 0..2 {
            s.push(
                b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":\"read\",\"arguments\":\"{\\\"path\\\":\\\"a.rs\\\"}\"}}]}}]}\n",
                &mut |_| (),
            )?;
        }
        s.push(
            b"data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n",
            &mut |_| (),
        )?;
        let v: Value = serde_json::from_str(&s.finish()?)?;
        assert_eq!(v["tool"], "read");
        assert_eq!(v["path"], "a.rs");
        Ok(())
    }
    #[test]
    fn context_failures_are_distinct_from_tool_and_quota_failures() {
        for reason in [
            "context_length_exceeded",
            "exceed_context_size_error",
            "Maximum context length is 4096 tokens",
        ] {
            assert!(context_error(
                json!({"error":{"message":reason}}).to_string().as_bytes()
            ));
        }
        assert!(!context_error(br#"{"error":{"code":"invalid_tools"}}"#));
        assert!(!context_error(br#"{"error":{"message":"quota exceeded"}}"#));
        assert!(!context_error(b"plain text echoed by a proxy"));
    }

    #[test]
    fn parse_models_reads_provider_contexts() {
        let v: Value = serde_json::json!({"data":[
            {"id":"openai/gpt-x","context_length":131072},
            {"id":"local-model","max_model_len":32768},
            {"id":"plain"},
            {"id":"wind","context_window":200000},
            {"id":42},
            {"id":"tiny","context_length":512},
        ]});
        let got = parse_models(&v);
        assert_eq!(got.len(), 5);
        assert_eq!(got[0].context, Some(131072));
        assert_eq!(got[1].context, Some(32768));
        assert_eq!(got[2].context, None);
        assert_eq!(got[3].context, Some(200000));
        assert_eq!(got[4].context, None);
    }
    #[test]
    fn parse_models_context_fallbacks() {
        let v: Value = serde_json::json!({"data":[
            {"id":"a","context_length":0,"max_model_len":32768},
            {"id":"b","context_length":"128000"},
            {"id":"c","max_context_length":1024},
            {"id":"d","context_length":5000000000u64,"context_window":65536},
        ]});
        let got = parse_models(&v);
        assert_eq!(got[0].context, Some(32768));
        assert_eq!(got[1].context, Some(128000));
        assert_eq!(got[2].context, Some(1024));
        assert_eq!(got[3].context, Some(65536));
        let known: Value =
            serde_json::json!({"data":[{"id":"gpt-4o-mini"},{"id":"unknown-model"}]});
        let got = parse_models(&known);
        assert_eq!(got[0].context, Some(128_000));
        assert_eq!(got[1].context, None);
    }
    #[test]
    fn secret_corpus() {
        let cases: Vec<(bool, Value)> =
            serde_json::from_str(include_str!("model/secret_cases.json")).unwrap();
        let (mut tp, mut fp, mut missed, mut tn) = (0, 0, 0, 0);
        for (idx, (blocked, value)) in cases.into_iter().enumerate() {
            let body = json!({"messages":[value],"model":"local","tools":tool_schema(false,false)});
            // Handled = blocked outright or redacted on egress (the
            // secret value no longer appears in the outbound copy).
            let actual = match cloud_body(&body) {
                Err(_) => true,
                Ok(out) => out != body,
            };
            if actual != blocked {
                eprintln!("Unexpected disposition for synthetic case {idx}")
            }
            match (actual, blocked) {
                (true, true) => tp += 1,
                (true, false) => fp += 1,
                (false, true) => missed += 1,
                _ => tn += 1,
            }
        }
        println!("tp={tp} fp={fp} fn={missed} tn={tn}");
        assert_eq!((fp, missed), (0, 0));
        assert!(tp > 0 && tn > 0);
        let fixture = "SYNTHETIC.LITERAL";
        let out = cloud_body(&json!({"tools":[{"arg":{"token":fixture}}]})).unwrap();
        assert!(!out.to_string().contains(fixture));
        assert!(out.to_string().contains("[REDACTED]"));
    }

    #[test]
    fn secret_timing() {
        let payload = json!({"messages":[{"role":"system","content":"let x = sample::value();\n".repeat(40000)}]});
        let start = std::time::Instant::now();
        cloud_body(std::hint::black_box(&payload)).unwrap();
        println!("1000000 bytes {:?}", start.elapsed());
    }

    #[test]
    fn secret_scan() {
        assert_eq!(
            find_secret("key is sk-proj-abcdefghijklmnop"),
            Some("api key")
        );
        assert_eq!(
            find_secret("-----BEGIN RSA PRIVATE KEY-----"),
            Some("private key")
        );
        assert_eq!(
            find_secret("password: correcthorsebatterystaple"),
            Some("credential assignment")
        );
        assert_eq!(find_secret("the password policy is strict"), None);
        assert_eq!(find_secret("your api_key here"), None);
        assert_eq!(find_secret("ordinary code about secrets management"), None);
        assert_eq!(find_secret("AKIAIOSFODNN7EXAMPLE"), Some("aws access key"));
    }
    #[test]
    fn cloud_redacts_assignments_instead_of_blocking() {
        let payload = json!({"messages":[{"role":"user","content":"deploy with password: correcthorsebatterystaple please"}]});
        let out = cloud_body(&payload).unwrap();
        let text = out["messages"][0]["content"].as_str().unwrap();
        assert!(!text.contains("correcthorsebatterystaple"), "{text}");
        assert!(text.contains("[REDACTED]"), "{text}");
        let structured =
            json!({"messages":[{"role":"user","content":"x"}], "password": "hunter2hunter2"});
        let out = cloud_body(&structured).unwrap();
        assert_eq!(out["password"], "[REDACTED]");
        assert!(cloud_body(&json!({"messages":[{"role":"user","content":"key sk-proj-abcdefghijklmnop1234567890"}]})).is_err());
        let out = cloud_body(&json!({"messages":[{"role":"user","content":"password: \"abc\\\"defSECRETtail\" and password == \"hunter2literal\" and password: None actualsecretwords"}]})).unwrap();
        let text = out["messages"][0]["content"].as_str().unwrap();
        assert!(!text.contains("defSECRETtail"), "{text}");
        assert!(!text.contains("hunter2literal"), "{text}");
        assert!(!text.contains("actualsecretwords"), "{text}");
        let multi = cloud_body(&json!({"messages":[{"role":"user","content":"password: \"line1\nSECRETtail2\" rest"}]})).unwrap();
        assert!(
            !multi["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("SECRETtail2")
        );
        let benign =
            cloud_body(&json!({"messages":[{"role":"user","content":"password == expected"}]}))
                .unwrap();
        assert_eq!(benign["messages"][0]["content"], "password == expected");
        let out = cloud_body(&json!({"messages":[{"role":"user","content":"password := hunter2hunter2 then password: \"abc\\\"defSECRETtail\" and password: my secret phrase words"}]})).unwrap();
        let text = out["messages"][0]["content"].as_str().unwrap();
        assert!(text.contains("[REDACTED]"), "{text}");
        assert!(!text.contains("hunter2hunter2"), "{text}");
        assert!(!text.contains("defSECRETtail"), "{text}");
        assert!(!text.contains("secret phrase"), "{text}");
        let keyed = cloud_body(&json!({"token=plaINsecret99": 1})).unwrap();
        assert!(!keyed.to_string().contains("plaINsecret99"), "{keyed}");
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

#[cfg(test)]
mod endpoint_tests {
    use super::*;
    #[test]
    fn lan_endpoint_and_effort_survive_check() {
        let mut s = Settings {
            endpoint: "http://192.168.1.50:1234/v1".into(),
            effort: "high".into(),
            ..Default::default()
        };
        s.check().unwrap();
        assert_eq!(s.endpoint, "http://192.168.1.50:1234/v1");
        let mut bad = Settings {
            endpoint: "http://8.8.8.8:1234/v1".into(),
            ..Default::default()
        };
        assert!(bad.check().is_err());
        let mut bad_effort = Settings {
            effort: "turbo".into(),
            ..Default::default()
        };
        assert!(bad_effort.check().is_err());
    }
}
