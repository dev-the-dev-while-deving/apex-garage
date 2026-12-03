//! Vehicle spec format.
//!
//! A vehicle is an assembly of components, each with physical data. Every value records its
//! provenance (published, measured or estimated). See `docs/PLAN.md`, Step 1.

/// Version tag every vehicle file must carry.
pub const FORMAT: &str = "apex-vehicle/0.1";

#[cfg(test)]
mod tests {
    #[test]
    fn format_tag_is_versioned() {
        assert!(super::FORMAT.starts_with("apex-vehicle/"));
    }
}
