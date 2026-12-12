Feature: Ordered batched handler output

  Batched workers submit several records per write. The externally visible
  contract is unchanged: output order follows logging order, an acknowledged
  flush covers everything logged before it, and close drains what was already
  accepted.

  Scenario: Flush separates two groups of records
    Given a file handler with two records followed by a flush and a third record
    When the handler drains the ready commands
    Then the file holds both flushed records before the third is written

  Scenario: A burst of records appears exactly once
    Given a file handler accepting a burst of records
    When the handler flushes
    Then every record appears exactly once in order

  Scenario: Close drains a queued tail
    Given a file handler with accepted records waiting in its queue
    When the last sender closes
    Then all accepted records are written before close returns