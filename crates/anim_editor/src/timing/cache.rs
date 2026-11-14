//! Content-addressed timing view cache (spec §43 implementation step 2).
//!
//! Every view is derived from (document digest, scene revision, view
//! configuration digest) — the cache key IS that triple, so a hit can
//! never disagree with a fresh derive. Eviction is deterministic (oldest
//! key by canonical order, never wall-clock), keeping §43's requirement
//! that repeated/cache-state-varying reads yield identical results.

use super::dope_sheet::ViewConfig;
use super::error::TimingResult;
use super::model::DopeSheetModel;
use anim_core::Revision;
use anim_project::ProjectDocument;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Cache key: (document digest, revision, view-config digest).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CacheKey {
    pub document_digest: [u8; 32],
    pub revision: u64,
    pub config_digest: [u8; 32],
}

/// Compute the cache key for a (document, config) pair. The document is
/// canonicalized + hashed (validation runs first — an invalid document
/// never populates the cache).
pub fn cache_key(
    document: &ProjectDocument,
    config: &ViewConfig,
) -> TimingResult<CacheKey> {
    let digest = anim_project::schema::document_hash(document).map_err(|e| {
        super::error::TimingError::Validation(format!("document hash: {e}"))
    })?;
    Ok(CacheKey {
        document_digest: digest.0,
        revision: document.revision.0,
        config_digest: config.digest(),
    })
}

/// Bounded, deterministic dope-sheet model cache.
#[derive(Debug, Default)]
pub struct TimingViewCache {
    entries: BTreeMap<CacheKey, Arc<DopeSheetModel>>,
    capacity: usize,
    hits: u64,
    misses: u64,
}

/// Default bound: 32 models (one per open view configuration; oversized
/// sessions evict in canonical key order).
pub const DEFAULT_VIEW_CACHE_CAPACITY: usize = 32;

impl TimingViewCache {
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_VIEW_CACHE_CAPACITY)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self { entries: BTreeMap::new(), capacity: capacity.max(1), hits: 0, misses: 0 }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Hit/miss counters — diagnostics only, never read by derivation.
    pub fn counters(&self) -> (u64, u64) {
        (self.hits, self.misses)
    }

    pub fn get(&mut self, key: &CacheKey) -> Option<Arc<DopeSheetModel>> {
        match self.entries.get(key) {
            Some(model) => {
                self.hits += 1;
                Some(Arc::clone(model))
            }
            None => {
                self.misses += 1;
                None
            }
        }
    }

    /// Insert, evicting the canonically-smallest key when over capacity.
    pub fn insert(&mut self, key: CacheKey, model: Arc<DopeSheetModel>) {
        self.entries.insert(key, model);
        while self.entries.len() > self.capacity {
            let oldest = self
                .entries
                .keys()
                .next()
                .cloned()
                .expect("capacity >= 1 and map nonempty");
            self.entries.remove(&oldest);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Derive-through-cache: fresh derive on miss, exact reuse on hit.
    /// The returned model is bit-identical to a cacheless derive of the
    /// same triple (proven by the purity suite).
    pub fn dope_sheet(
        &mut self,
        document: &ProjectDocument,
        revision: Revision,
        config: &ViewConfig,
    ) -> TimingResult<Arc<DopeSheetModel>> {
        let key = cache_key(document, config)?;
        if let Some(model) = self.get(&key) {
            return Ok(model);
        }
        let model = super::dope_sheet::derive_dope_sheet(document, revision, config)?;
        self.insert(key, Arc::clone(&model));
        Ok(model)
    }
}
