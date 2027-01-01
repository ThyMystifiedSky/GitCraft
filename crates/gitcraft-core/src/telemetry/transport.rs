//! The relay accepts an array of OpenPanel /track envelopes. Direct delivery
//! uses one envelope per POST and is only for explicitly public clients.
use super::{state::State, Sample};
use serde::Serialize;
use std::{future::Future, path::PathBuf, time::Duration};
use tokio::sync::mpsc;

pub(super) const BATCH: usize = 8;
pub(super) const ATTEMPTS: u32 = 3;

#[derive(Clone, Copy)]
pub(super) struct Provider {
    pub endpoint: &'static str,
    // None means the relay supplies credentials server-side.
    pub public_client_id: Option<&'static str>,
    pub dashboard: Option<&'static str>,
    pub channel: Channel,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
#[allow(dead_code)] // No approved production configuration yet.
pub(super) enum Channel {
    Stable,
    Preview,
    Test,
}

impl Provider {
    pub fn valid(self) -> bool {
        let Ok(url) = url::Url::parse(self.endpoint) else {
            return false;
        };
        let local = cfg!(test)
            && matches!(self.channel, Channel::Test)
            && url.scheme() == "http"
            && url.host_str() == Some("127.0.0.1");
        (local || (url.scheme() == "https" && !matches!(self.channel, Channel::Test)))
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && self.public_client_id.is_none_or(|id| {
                !id.is_empty()
                    && id.len() <= 128
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            })
    }
}

#[derive(Serialize)]
struct Track<'a> {
    r#type: &'static str,
    payload: Payload<'a>,
}

#[derive(Serialize)]
struct Payload<'a> {
    #[serde(rename = "profileId")]
    profile_id: &'a str,
    name: super::Event,
    properties: Properties,
}

#[derive(Serialize)]
struct Properties {
    __geo: bool,
    schema: u8,
    version: &'static str,
    os: &'static str,
    arch: &'static str,
    channel: Channel,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration: Option<super::Bucket>,
}

fn envelope(id: &str, sample: Sample, channel: Channel) -> Track<'_> {
    Track {
        r#type: "track",
        payload: Payload {
            profile_id: id,
            name: sample.event,
            properties: Properties {
                __geo: false,
                schema: 1,
                version: super::VERSION,
                os: std::env::consts::OS,
                arch: std::env::consts::ARCH,
                channel,
                duration: sample.duration,
            },
        },
    }
}

pub(super) enum Outcome {
    Done,
    Retry,
    Stop,
}

pub(super) trait Transport {
    fn send(&self, batch: &[Sample]) -> impl Future<Output = Outcome> + Send;
}

pub(super) struct Http {
    client: reqwest::Client,
    provider: Provider,
    id: String,
}

impl Http {
    pub fn new(provider: Provider, id: String) -> Option<Self> {
        // Same provider as the update and hosting clients.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let builder = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none());
        #[cfg(test)]
        let builder = builder.no_proxy();
        Some(Self {
            client: builder.build().ok()?,
            provider,
            id,
        })
    }
}

impl Transport for Http {
    async fn send(&self, batch: &[Sample]) -> Outcome {
        let request = self.client.post(self.provider.endpoint);
        let events = batch
            .iter()
            .map(|s| envelope(&self.id, *s, self.provider.channel))
            .collect::<Vec<_>>();
        let request = if let Some(id) = self.provider.public_client_id {
            let [event] = events.as_slice() else {
                return Outcome::Stop;
            };
            request.header("openpanel-client-id", id).json(event)
        } else {
            request.json(&events)
        };
        match request.send().await {
            Ok(response) if response.status().is_success() => Outcome::Done,
            Ok(response) if response.status().is_server_error() => Outcome::Retry,
            // Includes rate limits, bad credentials and redirects. Stop this
            // session instead of hammering the endpoint or following redirects.
            Ok(_) => Outcome::Stop,
            Err(e) if e.is_connect() || e.is_timeout() => Outcome::Retry,
            Err(_) => Outcome::Stop,
        }
    }
}

pub(super) async fn deliver(
    transport: impl Transport,
    mut queue: mpsc::Receiver<Sample>,
    dir: PathBuf,
    expected: State,
    limit: usize,
    delay: Duration,
) {
    while let Some(first) = queue.recv().await {
        let mut batch = vec![first];
        let until = tokio::time::Instant::now() + delay;
        while batch.len() < limit {
            match tokio::time::timeout_at(until, queue.recv()).await {
                Ok(Some(next)) => batch.push(next),
                _ => break,
            }
        }
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                tokio::time::sleep(delay * (1 << (attempt - 1))).await;
            }
            if State::read(&dir) != expected {
                return;
            }
            match transport.send(&batch).await {
                Outcome::Done => break,
                Outcome::Stop => return,
                Outcome::Retry if attempt + 1 == ATTEMPTS => return,
                Outcome::Retry => (),
            }
        }
    }
}
