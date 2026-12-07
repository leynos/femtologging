Feature: Ordered batched handler output

  A batched worker submits several records per write. The Rust-facing contract
  is that the bytes written are exactly the bytes the per-record path produced,
  in logging order, and that an explicit flush is acknowledged only after the
  records queued before it.

  Scenario: Flush separates two groups of records
    Given a worker with two records followed by a flush and a third record
    When the worker drains the ready commands
    Then the first two records are submitted before the flush acknowledgement
    And the third record is submitted after that acknowledgement

  Scenario: A short write retains the unwritten suffix
    Given a writer that accepts only part of each submitted byte sequence
    When a batch containing Unicode and empty messages is written
    Then every expected byte appears exactly once in order

  Scenario: Close drains a queued tail
    Given a handler with accepted records waiting in its queue
    When the last sender closes and the writer makes progress
    Then all queued records are attempted before worker completion