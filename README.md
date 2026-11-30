Parsing and manipulation of patch files
---------------------------------------

This crate provides support for parsing and editing of unified diff files, as
well as related files (e.g. quilt).

## Features

- **Traditional parsing**: Parse patch files into structured data
- **Lossless parsing**: Parse patch files while preserving all formatting and whitespace using the `edit` module

## Parse and apply a unified diff

```rust
use patchkit::{unified::{splitlines, UnifiedPatch}, ContentPatch};

let diff = b"--- a/file.txt\n+++ b/file.txt\n@@ -1 +1 @@\n-before\n+after\n";
let patch = UnifiedPatch::parse_patch(splitlines(diff)).unwrap();

let updated = patch.apply_exact(b"before\n").unwrap();
assert_eq!(updated, b"after\n");
```

## Inspect a patch while preserving its formatting

```rust
use patchkit::edit;

let patch_text = r#"--- a/file.txt
+++ b/file.txt
@@ -1,3 +1,3 @@
 line 1
-line 2
+line 2 modified
 line 3
"#;

let parsed = edit::parse(patch_text);
assert!(parsed.ok());
let patch = parsed.tree();

for patch_file in patch.patch_files() {
    for hunk in patch_file.hunks() {
        for line in hunk.lines() {
            if let Some(text) = line.text() {
                println!("{}", text);
            }
        }
    }
}
```
