//! Host command boundary. The channel versions of open and attach require Tauri.
use async_channel::Receiver;
use aurora_host::Host;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone)]
pub struct Pty(pub Arc<dyn Host>);
#[derive(Clone, Deserialize)]
pub struct Profile {
    pub id: String,
    pub label: String,
    pub exe: String,
    pub enabled: bool,
    pub health: Value,
}
#[derive(Clone, Debug, Deserialize)]
pub struct AgentShell {
    pub id: u32,
    pub title: String,
    pub shell: String,
}
#[derive(Deserialize)]
pub struct Opened {
    pub id: u32,
    pub exe: String,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Output {
    Data { data: String },
    Exit { code: u32 },
}
fn decode<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}
impl Pty {
    pub async fn profiles(&self) -> Result<Vec<Profile>, String> {
        #[derive(Deserialize)]
        struct Profiles {
            profiles: Vec<Profile>,
        }
        let result: Profiles = decode(self.0.call("shell_profiles_get", json!({})).await?)?;
        Ok(result
            .profiles
            .into_iter()
            .filter(|p| p.enabled && p.health["state"] != "failed")
            .collect())
    }
    pub async fn open(
        &self,
        profile: &str,
        title: &str,
        cwd: Option<&str>,
        (rows, cols): (u16, u16),
    ) -> Result<Opened, String> {
        decode(
            self.0
                .call(
                    "terminal_pty_open_events",
                    json!({"profile":profile,"title":title,"cwd":cwd,"rows":rows,"cols":cols}),
                )
                .await?,
        )
    }
    pub async fn attach(&self, id: u32) -> Result<Receiver<Value>, String> {
        // Attaching may synchronously send the entire replay.
        let rx = self.0.events(&format!("terminal-pty-{id}"));
        self.0
            .call("terminal_pty_attach_events", json!({"id":id}))
            .await?;
        Ok(rx)
    }
    pub async fn write(&self, id: u32, data: String) -> Result<(), String> {
        self.0
            .call("terminal_pty_write", json!({"id":id,"data":data}))
            .await
            .map(drop)
    }
    pub async fn resize(&self, id: u32, (rows, cols): (u16, u16)) -> Result<(), String> {
        self.0
            .call(
                "terminal_pty_resize",
                json!({"id":id,"rows":rows,"cols":cols}),
            )
            .await
            .map(drop)
    }
    pub async fn running(&self, id: u32) -> Result<Vec<String>, String> {
        #[derive(Deserialize)]
        struct Child {
            name: String,
        }
        let children: Vec<Child> = decode(
            self.0
                .call("terminal_pty_running", json!({"id":id}))
                .await?,
        )?;
        Ok(children.into_iter().map(|c| c.name).collect())
    }
    pub async fn kill(&self, id: u32) -> Result<(), String> {
        self.0
            .call("terminal_pty_kill", json!({"id":id}))
            .await
            .map(drop)
    }
    pub fn agents(&self) -> Receiver<Value> {
        self.0.events("terminal-opened")
    }
    pub fn exits(&self) -> Receiver<Value> {
        self.0.events("terminal-exited")
    }
}
