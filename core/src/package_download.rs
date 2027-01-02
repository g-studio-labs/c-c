//! La versión de un paquete de aprovisionamiento, bajada para prepararla en
//! esta máquina. Aquí no se comprueba nada: quien la prepara
//! (`cac_mcp::package::prepare`) la compara con el hash fijado en la config.

use serde_json::Value;

use crate::{ApiError, Core};

pub struct PackageDownload {
    /// La lista de ficheros, como la escribió el backend.
    pub files: Value,
    pub archive: Vec<u8>,
}

impl Core {
    pub async fn download_package(&self, org_id: &str, package_id: &str, seq: i64) -> Result<PackageDownload, ApiError> {
        let base = format!("/api/v1/organizations/{org_id}/provisioning-packages/{package_id}/versions/{seq}");
        let version: Value = self.get(&base).await?;
        let archive = self.download(&format!("{base}/archive")).await?;
        Ok(PackageDownload { files: version["files"].clone(), archive })
    }
}
