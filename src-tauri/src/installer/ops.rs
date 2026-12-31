//! What installing, updating and removing a package have in common: the package itself and
//! everything in the app a change to it has to reach. Cloneable handles, so a job can take them
//! along without holding on to `AppState`.

use std::sync::Arc;

use super::steps::InstallCtx;
use crate::core::errors::{AppError, AppResult};
use crate::core::events::EventSink;
use crate::core::state::{AppState, SitesLock};
use crate::core::text::msg;
use crate::process::supervisor::Supervisor;
use crate::services::traits::{InstalledVersion, Package};

pub(super) struct PackageOps {
    pub(super) pkg: Arc<dyn Package>,
    pub(super) ctx: InstallCtx,
    /// `None` means no runtime at all, so there is nothing that could be running.
    pub(super) sup: Option<Arc<Supervisor>>,
    pub(super) sites_ops: SitesLock,
    pub(super) sink: Arc<dyn EventSink>,
}

impl PackageOps {
    pub(super) fn of(state: &AppState, id: &str) -> AppResult<Self> {
        Ok(Self {
            ctx: state.install_ctx()?,
            pkg: state.registry.get(id).ok_or_else(|| {
                AppError::not_found(msg!("Paket bulunamadı: {id}", "Package not found: {id}"))
            })?,
            sup: state.supervisor().ok(),
            sites_ops: state.sites_ops.clone(),
            sink: state.sink.clone(),
        })
    }

    pub(super) fn installed(&self) -> Vec<InstalledVersion> {
        self.pkg.installed(&self.ctx.paths)
    }
}
