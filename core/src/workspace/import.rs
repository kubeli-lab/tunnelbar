//! Bringing the Forwards of a Kubeport configuration in as saved entries.

use std::path::Path;

use super::*;
use crate::kubeport::{self, ImportReport};

impl Workspace {
    /// Saves the Forwards of a Kubeport configuration as Forward entries, and says what it did.
    /// `path` is the file to read; `None` looks where Kubeport keeps it. The file is only read.
    ///
    /// An entry that is already here (same cluster, namespace, target and ports) is skipped, so a
    /// second import adds nothing. A name that is taken gets a suffix. An entry the validation of
    /// a saved Forward refuses is listed in the report and the others still come in. Nothing is
    /// started and Cloudflare is not called. No file is not an error; a file that is not
    /// Kubeport's TOML is.
    pub fn import_kubeport(&self, path: Option<&Path>) -> Result<ImportReport> {
        self.import(path, false)
    }

    /// The import of the first launch: runs once, then records that it did in the configuration,
    /// whatever it found (no file included), so a Forward the user deletes later does not come
    /// back and installing Kubeport later changes nothing. `None` when it already ran. A file
    /// that cannot be read ends the run too: the error is returned this once, and the import is
    /// there to run by hand when the file is fixed.
    pub fn import_kubeport_on_first_launch(&self) -> Result<Option<ImportReport>> {
        if lock(&self.config).imported_kubeport {
            return Ok(None);
        }
        self.import(None, true).map(Some)
    }

    fn import(&self, path: Option<&Path>, first_launch: bool) -> Result<ImportReport> {
        let path = path.map_or_else(|| kubeport::default_path(&self.env.home), Path::to_owned);
        let parsed = match kubeport::read(&path) {
            Ok(Some(parsed)) => parsed,
            read => {
                if first_launch {
                    self.edit(|config| {
                        config.imported_kubeport = true;
                        Ok(())
                    })?;
                }
                return match read {
                    Err(e) => Err(e.into()),
                    _ => Ok(ImportReport::absent(path)),
                };
            }
        };
        let mut report = None;
        self.edit_if_changed(|config| {
            // Planned against what is saved now, under the lock: two imports cannot both add.
            let (new, planned) = kubeport::plan(&config.tunnels, parsed, path);
            let mut changed = !new.is_empty();
            for spec in new {
                config.upsert(spec)?;
            }
            if first_launch && !config.imported_kubeport {
                config.imported_kubeport = true;
                changed = true;
            }
            report = Some(planned);
            Ok(changed)
        })?;
        Ok(report.expect("the change ran"))
    }
}
