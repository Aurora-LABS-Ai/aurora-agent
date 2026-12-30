//! The link to the strips.
//!
//! Today: this computer's Bluetooth, through `btleplug`, on Windows. Other
//! systems get a bridge that says plainly it is not available there (on Linux
//! btleplug needs the system dbus library; see Cargo.toml). The ESP32 Alvan
//! ordered becomes a second bridge here, behind the same three calls.

use std::time::Duration;

#[cfg(not(windows))]
use super::protocol::StripState;

/// A BanlanX strip heard during a scan.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub address: String,
    /// What it advertises; many strips advertise none.
    pub name: Option<String>,
    pub rssi: Option<i16>,
}

/// `FF:FF:11:7A:AF:53`, `ff-ff-11-7a-af-53` and `FFFF117AAF53` are one address.
pub fn same_address(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.chars().filter(char::is_ascii_hexdigit).map(|c| c.to_ascii_uppercase()).collect::<String>();
    let (a, b) = (norm(a), norm(b));
    !a.is_empty() && a == b
}

#[cfg(windows)]
pub use ble::{Bridge, Link};

#[cfg(not(windows))]
pub use unavailable::{Bridge, Link};

/// How long to wait for a status reply.
pub const STATUS_TIMEOUT: Duration = Duration::from_millis(2_500);
/// Direct opens tried (a second apart) before falling back to a scan.
#[cfg_attr(not(windows), allow(dead_code))]
const DIRECT_TRIES: u32 = 3;

#[cfg(windows)]
mod ble {
    use std::sync::Arc;
    use std::time::Duration;

    use btleplug::api::{Central, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType};
    use btleplug::platform::{Adapter, Manager, Peripheral};
    use futures::StreamExt;
    use tokio::sync::{broadcast, Mutex};

    use super::{same_address, Found, DIRECT_TRIES, STATUS_TIMEOUT};
    use crate::lights::protocol::{self, StatusReader, StripState};

    /// This computer's Bluetooth adapter.
    pub struct Bridge {
        adapter: Adapter,
    }

    impl Bridge {
        pub async fn open() -> Result<Self, String> {
            let manager = Manager::new().await.map_err(|e| format!("Bluetooth is not available: {e}"))?;
            let adapter = manager
                .adapters()
                .await
                .map_err(|e| format!("could not list Bluetooth adapters: {e}"))?
                .into_iter()
                .next()
                .ok_or_else(|| "this computer has no Bluetooth adapter".to_string())?;
            Ok(Self { adapter })
        }

        /// Listen for `wait` and list every BanlanX strip heard.
        pub async fn scan(&self, wait: Duration) -> Result<Vec<Found>, String> {
            self.adapter
                .start_scan(ScanFilter::default())
                .await
                .map_err(|e| format!("could not start a Bluetooth scan: {e}"))?;
            tokio::time::sleep(wait).await;
            let mut out = Vec::new();
            for p in self.adapter.peripherals().await.map_err(|e| e.to_string())? {
                let Ok(Some(props)) = p.properties().await else { continue };
                if !props.manufacturer_data.contains_key(&protocol::MANUFACTURER_ID) {
                    continue;
                }
                out.push(Found { address: p.address().to_string(), name: props.local_name, rssi: props.rssi });
            }
            out.sort_by_key(|f| std::cmp::Reverse(f.rssi.unwrap_or(i16::MIN)));
            Ok(out)
        }

        /// Find `address` (scanning up to `wait`), connect, and open its
        /// command channel.
        pub async fn connect(&self, address: &str, wait: Duration) -> Result<Link, String> {
            // Each step is timed and logged: connecting took 16–25 s on
            // Alvan's ceiling (2026-11-05) where a Python test took 1.7 s, and
            // the line says which step the time went to.
            let started = std::time::Instant::now();
            let mut steps: Vec<(&str, u128)> = Vec::new();
            let mut mark = std::time::Instant::now();
            let mut step = |name: &'static str, steps: &mut Vec<(&str, u128)>| {
                steps.push((name, mark.elapsed().as_millis()));
                mark = std::time::Instant::now();
            };
            let result = self.connect_steps(address, wait, &mut steps, &mut step).await;
            let line = steps.iter().map(|(n, ms)| format!("{n} {ms} ms")).collect::<Vec<_>>().join(", ");
            crate::logging::log_info(
                "lights",
                &format!(
                    "{address}: {} in {} ms ({line})",
                    if result.is_ok() { "connected" } else { "connection failed" },
                    started.elapsed().as_millis()
                ),
            );
            result
        }

        async fn connect_steps(
            &self,
            address: &str,
            wait: Duration,
            steps: &mut Vec<(&'static str, u128)>,
            step: &mut impl FnMut(&'static str, &mut Vec<(&'static str, u128)>),
        ) -> Result<Link, String> {
            // The address is known, so open the strip from it directly:
            // waiting for a fresh scan to hear its broadcast took 13 s on
            // 2026-11-05. Scanning stays as the fallback.
            let direct = match address.parse::<btleplug::api::BDAddr>() {
                Ok(addr) => self.adapter.add_peripheral(&btleplug::platform::PeripheralId::from(addr)).await.ok(),
                Err(_) => None,
            };
            if let Some(p) = direct {
                step("find (direct)", steps);
                // A direct open can fail once and work a second later. Retry
                // it before scanning: with a scan running, every step on this
                // dongle was 10–20 times slower (Side Panel took 30 s through
                // the scan path on 2026-11-05, 0.7 s connecting directly).
                for attempt in 1..=DIRECT_TRIES {
                    match self.open_strip(p.clone(), steps, step).await {
                        Ok(link) => return Ok(link),
                        Err(e) => {
                            crate::logging::log_info(
                                "lights",
                                &format!("{address}: direct open {attempt} of {DIRECT_TRIES} failed ({e})"),
                            );
                            step("direct failed", steps);
                            if attempt < DIRECT_TRIES {
                                tokio::time::sleep(Duration::from_secs(1)).await;
                            }
                        }
                    }
                }
            }
            let _ = self.adapter.start_scan(ScanFilter::default()).await;
            let deadline = tokio::time::Instant::now() + wait;
            let peripheral = loop {
                let found = self
                    .adapter
                    .peripherals()
                    .await
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .find(|p| same_address(&p.address().to_string(), address));
                if let Some(p) = found {
                    break p;
                }
                if tokio::time::Instant::now() >= deadline {
                    return Err("not heard: off, out of range, or held by another app".into());
                }
                tokio::time::sleep(Duration::from_millis(400)).await;
            };
            // Heard it: stop listening before connecting (see above).
            let _ = self.adapter.stop_scan().await;
            step("find (scan)", steps);
            self.open_strip(peripheral, steps, step).await
        }

        /// Connect to a found strip and open its command channel.
        async fn open_strip(
            &self,
            peripheral: Peripheral,
            steps: &mut Vec<(&'static str, u128)>,
            step: &mut impl FnMut(&'static str, &mut Vec<(&'static str, u128)>),
        ) -> Result<Link, String> {
            if !peripheral.is_connected().await.unwrap_or(false) {
                let connected = tokio::time::timeout(Duration::from_secs(20), peripheral.connect()).await;
                step("connect", steps);
                connected
                    .map_err(|_| "connecting took over 20 s".to_string())?
                    .map_err(|e| format!("could not connect: {e}"))?;
            }
            let discovered = peripheral.discover_services().await;
            step("services", steps);
            discovered.map_err(|e| format!("could not read its services: {e}"))?;
            let command = peripheral
                .characteristics()
                .into_iter()
                .find(|c| c.uuid.to_string().eq_ignore_ascii_case(protocol::COMMAND_UUID))
                .ok_or_else(|| "this device has no BanlanX command channel".to_string())?;
            // Status replies come back as notifications on the same channel.
            let (tx, _) = broadcast::channel::<Vec<u8>>(32);
            if peripheral.subscribe(&command).await.is_ok() {
                if let Ok(mut stream) = peripheral.notifications().await {
                    let tx = tx.clone();
                    tokio::spawn(async move {
                        while let Some(n) = stream.next().await {
                            let _ = tx.send(n.value);
                        }
                    });
                }
            }
            step("subscribe", steps);
            Ok(Link { peripheral, command, replies: tx, writing: Arc::new(Mutex::new(())) })
        }
    }

    /// One connected strip.
    #[derive(Clone)]
    pub struct Link {
        peripheral: Peripheral,
        command: Characteristic,
        replies: broadcast::Sender<Vec<u8>>,
        writing: Arc<Mutex<()>>,
    }

    impl Link {
        /// Send one command without waiting for the strip to confirm it
        /// (confirmed writes took 50–190 ms each on Alvan's ceiling).
        pub async fn send(&self, bytes: &[u8]) -> Result<(), String> {
            let _guard = self.writing.lock().await;
            tokio::time::timeout(
                Duration::from_secs(3),
                self.peripheral.write(&self.command, bytes, WriteType::WithoutResponse),
            )
            .await
            .map_err(|_| "the strip stopped answering".to_string())?
            .map_err(|e| format!("could not send: {e}"))
        }

        /// Ask the strip what it shows now.
        pub async fn read_state(&self) -> Result<StripState, String> {
            let mut replies = self.replies.subscribe();
            self.send(&protocol::status_query()).await?;
            let mut reader = StatusReader::default();
            tokio::time::timeout(STATUS_TIMEOUT, async {
                loop {
                    match replies.recv().await {
                        Ok(packet) => {
                            if let Some(state) = reader.feed(&packet) {
                                return Ok(state);
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => return Err("the strip disconnected".to_string()),
                    }
                }
            })
            .await
            .map_err(|_| "the strip did not report its state".to_string())?
        }

        pub async fn disconnect(&self) {
            let _ = self.peripheral.disconnect().await;
        }
    }
}

#[cfg(not(windows))]
mod unavailable {
    use std::time::Duration;

    use super::{Found, StripState};

    const WHY: &str = "Lights need Bluetooth through Windows; this system is not supported yet";

    pub struct Bridge;

    impl Bridge {
        pub async fn open() -> Result<Self, String> {
            Err(WHY.into())
        }
        pub async fn scan(&self, _wait: Duration) -> Result<Vec<Found>, String> {
            Err(WHY.into())
        }
        pub async fn connect(&self, _address: &str, _wait: Duration) -> Result<Link, String> {
            Err(WHY.into())
        }
    }

    #[derive(Clone)]
    pub struct Link;

    impl Link {
        pub async fn send(&self, _bytes: &[u8]) -> Result<(), String> {
            Err(WHY.into())
        }
        pub async fn read_state(&self) -> Result<StripState, String> {
            Err(WHY.into())
        }
        pub async fn disconnect(&self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::same_address;

    #[test]
    fn addresses_match_however_they_are_written() {
        assert!(same_address("FF:FF:11:7A:AF:53", "ff-ff-11-7a-af-53"));
        assert!(same_address("FF:FF:11:7A:AF:53", "FFFF117AAF53"));
        assert!(!same_address("FF:FF:11:7A:AF:53", "FF:FF:11:51:19:51"));
        assert!(!same_address("", ""));
    }
}
