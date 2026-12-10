//! Bounded, non-extracting readers for delivery artifacts.
use super::model::{Format, PackageMetadata, PackageSpec, PayloadEntry, PayloadManifest};
use anyhow::{Context, Result, bail, ensure};
use flate2::bufread::GzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

mod apk;
mod archive;
mod common;
mod deb;
mod metadata;
mod pacman;
mod rpm;
#[cfg(test)]
mod tests;

pub(crate) use common::inspect_with_profile;
pub use common::{
    ArtifactInspection, BINARY_CONTENTS_LIMIT, FILE_LIMIT, MEMBER_LIMIT, METADATA_LIMIT,
    TOTAL_LIMIT, expected_files, inspect, inspect_binary_contents,
};
