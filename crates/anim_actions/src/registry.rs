//! The versioned mechanic registry (spec §42).
//!
//! The registry is the versioned entry point to the library: it pins the
//! library version, exposes the templates and records which content hash a
//! project pinned. An unknown version aborts the load — the same contract
//! as the WP14 preset registry (ADR-0018 D7).

use crate::error::{ActionError, ActionResult};
use crate::library::{MechanicLibrary, MECHANIC_LIBRARY_VERSION};
use anim_assets::ContentHash;
use anim_core::MechanicTemplateId;

/// The hash domain of a registry document.
pub const REGISTRY_HASH_DOMAIN: &str = "anim_engine/mechanic_registry_v1";

/// The versioned registry of mechanic templates.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MechanicRegistry {
    /// The registry schema version.
    pub version: u32,
    /// The library.
    pub library: MechanicLibrary,
}

impl Default for MechanicRegistry {
    fn default() -> Self {
        Self::builtin()
    }
}

impl MechanicRegistry {
    /// The built-in registry.
    pub fn builtin() -> Self {
        Self { version: MECHANIC_LIBRARY_VERSION, library: MechanicLibrary::builtin() }
    }

    /// The pinned content hash of a template revision.
    pub fn pin(&self, id: MechanicTemplateId, revision: u32) -> Option<ContentHash> {
        self.library.revision(id, revision).map(|template| template.content_hash)
    }

    /// Verify that a pinned template still matches its hash.
    pub fn verify_pin(
        &self,
        id: MechanicTemplateId,
        revision: u32,
        expected: ContentHash,
    ) -> ActionResult<()> {
        let template = self.library.revision(id, revision).ok_or_else(|| {
            ActionError::UnknownRevision { template: id.0.to_string(), revision }
        })?;
        if template.content_hash != expected {
            return Err(ActionError::HashMismatch {
                expected: expected.to_hex(),
                found: template.content_hash.to_hex(),
            });
        }
        Ok(())
    }

    /// The digest of the registry.
    pub fn digest(&self) -> ContentHash {
        let bytes = serde_json::to_vec(&self.library).unwrap_or_default();
        ContentHash(anim_core::domain_hash(REGISTRY_HASH_DOMAIN, &bytes))
    }
}

/// Load a registry from its JSON document.
///
/// An unknown version aborts the load.
pub fn load_registry(json: &str) -> ActionResult<MechanicRegistry> {
    let document: serde_json::Value = serde_json::from_str(json).map_err(|e| {
        ActionError::InvalidTemplate(format!("mechanic registry is not valid JSON: {e}"))
    })?;
    let version = document
        .get("version")
        .and_then(|v| v.as_u64())
        .unwrap_or(MECHANIC_LIBRARY_VERSION as u64) as u32;
    if version != MECHANIC_LIBRARY_VERSION {
        return Err(ActionError::UnsupportedSchema {
            found: version,
            supported: MECHANIC_LIBRARY_VERSION,
        });
    }
    let library = match document.get("library") {
        Some(library) => {
            let library: MechanicLibrary = serde_json::from_value(library.clone())
                .map_err(|e| {
                    ActionError::InvalidTemplate(format!(
                        "mechanic library is malformed: {e}"
                    ))
                })?;
            library
        }
        None => MechanicLibrary::new(),
    };
    Ok(MechanicRegistry { version, library })
}

/// Serialize a registry to its JSON document.
pub fn registry_json(registry: &MechanicRegistry) -> ActionResult<String> {
    serde_json::to_string_pretty(registry)
        .map_err(|e| ActionError::InvalidTemplate(format!("mechanic registry: {e}")))
}
