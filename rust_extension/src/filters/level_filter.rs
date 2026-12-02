//! Builder and implementation for a level-based filter.

#[cfg(feature = "python")]
use pyo3::prelude::*;

#[cfg(feature = "python")]
use crate::macros::{AsPyDict, impl_as_pydict, py_setters};
use crate::{filters::FemtoFilter, level::FemtoLevel, log_record::FemtoLogRecord};

/// Accepts records within a configured severity band before they enter a handler queue.
#[derive(Debug)]
pub struct LevelFilter {
    /// Lowest severity accepted; less severe records are rejected when set.
    min_level: Option<FemtoLevel>,
    /// Highest severity accepted; more severe records are rejected when set.
    max_level: Option<FemtoLevel>,
}

impl FemtoFilter for LevelFilter {
    fn decision(
        &self,
        record: &mut FemtoLogRecord,
        _context: &mut crate::filters::FilterContext,
    ) -> crate::filters::FilterDecision {
        let level = record.level();
        let above_min = self.min_level.is_none_or(|min| level >= min);
        let below_max = self.max_level.is_none_or(|max| level <= max);
        crate::filters::FilterDecision::accept(above_min && below_max)
    }

    /// A level filter reads only the record's level, so capture can wait.
    fn inspects_traceback(&self) -> bool {
        false
    }
}

/// Builder for [`LevelFilter`].
#[cfg_attr(feature = "python", pyclass(from_py_object))]
#[derive(Clone, Debug, Default)]
pub struct LevelFilterBuilder {
    /// Optional minimum level, validated when the builder is converted into a filter.
    min_level: Option<FemtoLevel>,
    /// Optional maximum level, validated when the builder is converted into a filter.
    max_level: Option<FemtoLevel>,
}

impl LevelFilterBuilder {
    /// Create a new `LevelFilterBuilder`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the maximum level allowed.
    ///
    /// When called from Python, `level` may be a `FemtoLevel` instance or a recognized level string.
    pub fn with_max_level(mut self, level: FemtoLevel) -> Self {
        self.max_level = Some(level);
        self
    }

    /// Set the minimum level allowed.
    ///
    /// Use this for an "at or above" threshold, such as an alerts sink that
    /// should receive `ERROR` and `CRITICAL` only. `with_max_level` is the
    /// opposite bound, for a quiet sink that should receive everything up to a
    /// severity. Setting both accepts the inclusive band between them.
    ///
    /// When called from Python, `level` may be a `FemtoLevel` instance or a recognized level string.
    pub fn with_min_level(mut self, level: FemtoLevel) -> Self {
        self.min_level = Some(level);
        self
    }
}

impl super::FilterBuilderTrait for LevelFilterBuilder {
    type Filter = LevelFilter;

    fn build_inner(&self) -> Result<Self::Filter, super::FilterBuildError> {
        if self.min_level.is_none() && self.max_level.is_none() {
            return Err(super::FilterBuildError::InvalidConfig(
                concat!(
                    "min_level or max_level is required; expected one of ",
                    "TRACE|DEBUG|INFO|WARN|ERROR|CRITICAL"
                )
                .into(),
            ));
        }
        if let (Some(min), Some(max)) = (self.min_level, self.max_level)
            && min > max
        {
            return Err(super::FilterBuildError::InvalidConfig(
                "min_level must not be more severe than max_level".into(),
            ));
        }
        Ok(LevelFilter {
            min_level: self.min_level,
            max_level: self.max_level,
        })
    }
}

#[cfg(feature = "python")]
impl_as_pydict!(LevelFilterBuilder {
    set_opt_to_string min_level => "min_level",
    set_opt_to_string max_level => "max_level",
});

#[cfg(feature = "python")]
py_setters!(LevelFilterBuilder {
    min_level: py_with_min_level => "with_min_level", FemtoLevel, Some,
        "Set the minimum level permitted.",
    max_level: py_with_max_level => "with_max_level", FemtoLevel, Some,
        "Set the maximum level permitted.",
});

#[cfg(test)]
mod tests {
    //! Tests for the level filter builder.

    use super::*;
    use crate::filters::FilterBuilderTrait;
    use proptest::prelude::*;
    use rstest::rstest;

    fn record(level: FemtoLevel) -> FemtoLogRecord {
        FemtoLogRecord::new("core", level, "msg")
    }

    /// Every severity, least to most severe.
    const LEVELS: [FemtoLevel; 6] = [
        FemtoLevel::Trace,
        FemtoLevel::Debug,
        FemtoLevel::Info,
        FemtoLevel::Warn,
        FemtoLevel::Error,
        FemtoLevel::Critical,
    ];

    /// Every optional bound, with the unbounded side first.
    fn optional_levels() -> impl Iterator<Item = Option<FemtoLevel>> {
        std::iter::once(None).chain(LEVELS.into_iter().map(Some))
    }

    /// Every optional minimum/maximum pair.
    fn optional_level_pairs() -> impl Iterator<Item = (Option<FemtoLevel>, Option<FemtoLevel>)> {
        optional_levels()
            .flat_map(|min_level| optional_levels().map(move |max_level| (min_level, max_level)))
    }

    /// Every optional bound pair and record level.
    fn pair_level_combinations()
    -> impl Iterator<Item = (Option<FemtoLevel>, Option<FemtoLevel>, FemtoLevel)> {
        optional_level_pairs().flat_map(|(min_level, max_level)| {
            LEVELS
                .into_iter()
                .map(move |rec_level| (min_level, max_level, rec_level))
        })
    }

    /// Every severity, for properties that must range over the whole enum.
    fn level_strategy() -> impl Strategy<Value = FemtoLevel> {
        proptest::sample::select(&LEVELS[..])
    }

    /// Boundary cases for the quiet-sink, alerts and inclusive-band uses.
    ///
    /// The alerts rows set only `min_level`: `ERROR` and above reach the sink.
    #[rstest]
    #[case(None, Some(FemtoLevel::Info), FemtoLevel::Info, true)]
    #[case(None, Some(FemtoLevel::Info), FemtoLevel::Error, false)]
    #[case(None, Some(FemtoLevel::Error), FemtoLevel::Critical, false)]
    #[case(None, Some(FemtoLevel::Error), FemtoLevel::Warn, true)]
    #[case(Some(FemtoLevel::Error), None, FemtoLevel::Error, true)]
    #[case(Some(FemtoLevel::Error), None, FemtoLevel::Critical, true)]
    #[case(Some(FemtoLevel::Error), None, FemtoLevel::Warn, false)]
    #[case(Some(FemtoLevel::Error), None, FemtoLevel::Info, false)]
    #[case(Some(FemtoLevel::Info), Some(FemtoLevel::Warn), FemtoLevel::Info, true)]
    #[case(Some(FemtoLevel::Info), Some(FemtoLevel::Warn), FemtoLevel::Warn, true)]
    #[case(
        Some(FemtoLevel::Info),
        Some(FemtoLevel::Warn),
        FemtoLevel::Debug,
        false
    )]
    #[case(
        Some(FemtoLevel::Info),
        Some(FemtoLevel::Warn),
        FemtoLevel::Error,
        false
    )]
    fn level_filter_accepts_the_configured_bounds(
        #[case] min_level: Option<FemtoLevel>,
        #[case] max_level: Option<FemtoLevel>,
        #[case] rec_level: FemtoLevel,
        #[case] expected: bool,
    ) {
        let mut builder = LevelFilterBuilder::new();
        if let Some(min) = min_level {
            builder = builder.with_min_level(min);
        }
        if let Some(max) = max_level {
            builder = builder.with_max_level(max);
        }
        let filter = builder.build().expect("build should succeed");
        let mut record = record(rec_level);
        assert_eq!(filter.should_log(&mut record), expected);
    }

    /// Assert the build-success condition for one optional bound pair.
    fn assert_build_validity(min_level: Option<FemtoLevel>, max_level: Option<FemtoLevel>) {
        let builder = LevelFilterBuilder {
            min_level,
            max_level,
        };
        let has_bound = min_level.is_some() || max_level.is_some();
        let is_ordered = match (min_level, max_level) {
            (Some(min), Some(max)) => min <= max,
            _ => true,
        };
        assert_eq!(
            builder.build_inner().is_ok(),
            has_bound && is_ordered,
            "build validity for {min_level:?}..{max_level:?}"
        );
    }

    /// Assert the accept rule for one record level within an optional band.
    fn assert_accept_rule(
        min_level: Option<FemtoLevel>,
        max_level: Option<FemtoLevel>,
        rec_level: FemtoLevel,
    ) {
        let filter = LevelFilter {
            min_level,
            max_level,
        };
        let mut record = record(rec_level);
        let above_min = min_level.is_none_or(|bound| rec_level >= bound);
        let below_max = max_level.is_none_or(|bound| rec_level <= bound);
        assert_eq!(
            filter.should_log(&mut record),
            above_min && below_max,
            "accept rule for {min_level:?}..{max_level:?} at {rec_level:?}"
        );
    }

    /// The properties sample the domain; this test checks all of it.
    ///
    /// There are 49 optional bound pairs and 294 pair/level combinations.
    #[test]
    fn every_optional_bound_pair_matches_the_band_rule() {
        for (min_level, max_level) in optional_level_pairs() {
            assert_build_validity(min_level, max_level);
        }
        for (min_level, max_level, rec_level) in pair_level_combinations() {
            assert_accept_rule(min_level, max_level, rec_level);
        }
    }

    #[test]
    fn level_filter_requires_a_bound() {
        match LevelFilterBuilder::new().build() {
            Ok(_) => panic!("a bound is required"),
            Err(error) => assert!(
                error
                    .to_string()
                    .contains("min_level or max_level is required"),
                "unexpected message: {error}"
            ),
        }
    }

    #[test]
    fn level_filter_rejects_an_inverted_band() {
        let builder = LevelFilterBuilder::new()
            .with_min_level(FemtoLevel::Error)
            .with_max_level(FemtoLevel::Warn);
        match builder.build() {
            Ok(_) => panic!("an inverted band is refused"),
            Err(error) => assert!(
                error.to_string().contains("must not be more severe"),
                "unexpected message: {error}"
            ),
        }
    }

    proptest! {
        /// The accept rule is exactly the conjunction of the optional bounds.
        ///
        /// The named cases above pin the alerts and band examples; this
        /// property samples optional bounds and record levels, including the
        /// unbounded sides, while the exhaustive test covers all of them.
        #[test]
        fn decision_matches_the_optional_bounds(
            min in proptest::option::of(level_strategy()),
            max in proptest::option::of(level_strategy()),
            rec in level_strategy(),
        ) {
            assert_accept_rule(min, max, rec);
        }

        /// Building succeeds exactly when a bound is set and the band is ordered.
        #[test]
        fn build_succeeds_exactly_for_a_valid_bound_pair(
            min in proptest::option::of(level_strategy()),
            max in proptest::option::of(level_strategy()),
        ) {
            assert_build_validity(min, max);
        }
    }
}
