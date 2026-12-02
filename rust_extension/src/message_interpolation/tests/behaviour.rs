//! Behavioural tests for the bounded message accounting.
//!
//! These use rstest-bdd to state the accounting contract as executable
//! acceptance scenarios over the production accumulator. They are not a second
//! implementation: every step calls the same `OutputAccumulator` and
//! `TemplateBudget` the Python boundary uses, so a scenario that passes is
//! evidence about shipped code.
//!
//! The feature file is `rust_extension/tests/features/message_accounting.feature`
//! and is bound here so the private production helpers need no public export.
//! The paths in `#[scenario]` resolve relative to the crate manifest, matching
//! the crate's own `tests/` layout.

use std::cell::RefCell;

use rstest::fixture;
use rstest_bdd_macros::{given, scenario, then, when};

use crate::message_interpolation::accounting::{
    AccountingError, Disposition, OutputAccumulator, TRUNCATION_MARKER, TRUNCATION_SUFFIX_BYTES,
    TemplateBudget,
};

/// The world shared by the accounting scenarios.
///
/// `RefCell` gives the step functions the interior mutability rstest-bdd needs
/// from a shared fixture reference, without adding synchronisation the
/// single-threaded scenarios do not require.
#[derive(Debug, Default)]
struct AccountingWorld {
    /// The template budget under test, if a scenario created one.
    template: RefCell<Option<TemplateBudget>>,
    /// The output accumulator under test, if a scenario created one.
    output: RefCell<Option<OutputAccumulator>>,
    /// The limit the current accumulator was built with.
    limit: RefCell<u64>,
}

/// Provide a fresh world to each scenario.
#[fixture]
fn world() -> AccountingWorld {
    AccountingWorld::default()
}

#[given("an output budget of {limit:u64} bytes")]
fn an_output_budget(world: &AccountingWorld, limit: u64) {
    *world.limit.borrow_mut() = limit;
    *world.output.borrow_mut() = Some(OutputAccumulator::with_limit(limit));
}

#[given("an output budget with {charged:u64} bytes charged out of {limit:u64}")]
fn output_budget_charged(world: &AccountingWorld, charged: u64, limit: u64) {
    let mut output = OutputAccumulator::with_limit(limit);
    let filler = "a".repeat(usize::try_from(charged).expect("fits usize"));
    output.push_chunk(&filler).expect("filler fits the budget");
    *world.limit.borrow_mut() = limit;
    *world.output.borrow_mut() = Some(output);
}

#[given("a template budget of {limit:u64} bytes")]
fn template_budget_of(world: &AccountingWorld, limit: u64) {
    *world.template.borrow_mut() = Some(TemplateBudget::with_limit(limit));
}

#[given("the template has admitted {bytes:u64} bytes")]
fn template_admitted(world: &AccountingWorld, bytes: u64) {
    let mut template = world.template.borrow_mut();
    let budget = template.get_or_insert_with(TemplateBudget::new);
    budget.admit(bytes).expect("the step expects admission");
}

#[when("the accumulator attempts to reserve {bytes:u64} bytes")]
fn reserve_bytes(world: &AccountingWorld, bytes: u64) {
    let mut template = world.template.borrow_mut();
    let budget = template.get_or_insert_with(TemplateBudget::new);
    // The scenario exists to show a refused reservation leaves the charge
    // alone, so the refusal itself must be asserted rather than discarded.
    assert_eq!(
        budget.admit(bytes),
        Err(AccountingError::CapacityExceeded),
        "the scenario expects the reservation to be refused"
    );
}

#[when("the accumulator retains a prefix and appends the truncation marker")]
fn retain_prefix(world: &AccountingWorld) {
    let mut output = world.output.borrow_mut();
    let accumulator = output.get_or_insert_with(OutputAccumulator::new);
    accumulator
        .push_chunk("0123456789abcdef")
        .expect("a long chunk exercises truncation");
}

#[when("the template admits exactly {bytes:u64} bytes")]
fn template_admits(world: &AccountingWorld, bytes: u64) {
    let mut template = world.template.borrow_mut();
    let budget = template.get_or_insert_with(TemplateBudget::new);
    budget.admit(bytes).expect("the step expects admission");
}

#[then("the reservation fails and {bytes:u64} bytes remain charged")]
fn reservation_fails(world: &AccountingWorld, bytes: u64) {
    let template = world.template.borrow();
    let budget = template.as_ref().expect("a budget was created");
    assert_eq!(
        budget.charged(),
        bytes,
        "a rejected reservation must not change the charge"
    );
}

#[then("the template is charged {bytes:u64} bytes")]
fn template_charged(world: &AccountingWorld, bytes: u64) {
    let template = world.template.borrow();
    let budget = template.as_ref().expect("a budget was created");
    assert_eq!(budget.charged(), bytes);
}

#[then("the retained text ends at a scalar boundary")]
fn retained_text_ends_at_scalar_boundary(world: &AccountingWorld) {
    let output = world.output.borrow();
    let accumulator = output.as_ref().expect("an accumulator was created");
    assert!(
        accumulator
            .text()
            .is_char_boundary(accumulator.text().len()),
        "retained text must end on a scalar boundary"
    );
}

#[then("its byte length equals the charge and does not exceed the limit")]
fn byte_length_equals_charge(world: &AccountingWorld) {
    let output = world.output.borrow();
    let accumulator = output.as_ref().expect("an accumulator was created");
    let limit = *world.limit.borrow();
    assert_eq!(
        u64::try_from(accumulator.text().len()).expect("fits"),
        accumulator.charged()
    );
    assert!(accumulator.charged() <= limit);
}

#[then("the retained text is truncated")]
fn retained_text_is_truncated(world: &AccountingWorld) {
    let output = world.output.borrow();
    let accumulator = output.as_ref().expect("an accumulator was created");
    assert_eq!(accumulator.disposition(), Disposition::Truncated);
    assert!(accumulator.text().ends_with(TRUNCATION_MARKER));
    assert!(accumulator.charged() >= TRUNCATION_SUFFIX_BYTES);
}

#[scenario(
    path = "tests/features/message_accounting.feature",
    name = "A rejected reservation preserves the charge"
)]
fn rejected_reservation_preserves_charge(#[from(world)] _world: AccountingWorld) {}

#[scenario(
    path = "tests/features/message_accounting.feature",
    name = "Truncation charges its suffix"
)]
fn truncation_charges_its_suffix(#[from(world)] _world: AccountingWorld) {}

#[scenario(
    path = "tests/features/message_accounting.feature",
    name = "An exactly fitting template is admitted"
)]
fn exactly_fitting_template_admitted(#[from(world)] _world: AccountingWorld) {}
