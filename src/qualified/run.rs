//! Checkpointed execution. Compilers never receive a signing key.
use super::sdk_progress::Progress;
use super::{model::*, plan};
use crate::{
    cohort::{self, io},
    compatibility::*,
    delivery::{
        self,
        model::{PayloadEntry, PayloadManifest},
    },
    process, source,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

mod driver;
mod execution;
mod observation;
mod sdk;
mod stage;
mod support;
#[cfg(test)]
mod tests;
mod validation;
mod verification;

pub use execution::{execute, execute_with_retry};
pub use sdk::{inspect_sdk, sdk_tree};
pub use support::status;
pub use verification::{export, verify, verify_with_artifacts};
