Feature: Benchmark harness skeleton
  The benchmark harness must be runnable before any comparison is trusted.
  These scenarios describe the two observable outcomes of the skeleton: a
  labelled stub that reports no measurements, and a usage error that never
  claims success.

  Scenario: Run the stub smoke case
    Given a checkout with the benchmark skeleton
    When the smoke command runs from the repository root
    Then the process succeeds with the labelled stub success line
    And no benchmark result artefact is written

  Scenario: Reject an unsupported option
    Given a checkout with the benchmark skeleton
    When the runner is invoked with an unknown option
    Then the process exits with usage status 2
    And no stub success line is emitted
