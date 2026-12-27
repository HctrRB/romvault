pub mod archive_org;
pub mod json_feed;
pub mod lolroms;
pub mod minerva;
pub mod ranking;
pub mod retrostic;
pub mod romsfun;
pub mod vimm;
pub mod wowroms;

use anyhow::Result;
use async_trait::async_trait;

use crate::models::{RemoteRom, SearchQuery, SourceHealth};

/// Interfaz común que deben implementar todas las fuentes de ROMs en ROMVault.
#[async_trait]
pub trait RomSource: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    async fn search(&self, query: &SearchQuery) -> Result<Vec<RemoteRom>>;
    async fn browse_console(&self, console: &str, limit: usize) -> Result<Vec<RemoteRom>>;
    async fn health_check(&self) -> SourceHealth;
}
