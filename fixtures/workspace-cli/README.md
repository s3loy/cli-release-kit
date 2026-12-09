# parcel workspace fixture

A small two-member Cargo workspace used to exercise `relship` through its CLI.
It ships two binaries, selects a non-default release feature, generates a
nested resource layout, and checks successful and failing command behavior
from the extracted archive.

Run `relship plan`, `relship rehearse`, and `relship verify` from a fresh clone;
the crate has no registry dependencies and builds fully offline.
