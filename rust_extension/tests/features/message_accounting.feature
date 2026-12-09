Feature: Bounded message accounting
  The message boundary charges template and output text against independent
  64 KiB budgets. These scenarios pin the accounting contract the Python
  boundary depends on.

  Scenario: A rejected reservation preserves the charge
    Given a template budget of 10 bytes
    And the template has admitted 8 bytes
    When the accumulator attempts to reserve 3 bytes
    Then the reservation fails and 8 bytes remain charged

  Scenario: Truncation charges its suffix
    Given an output budget of 8 bytes
    When the accumulator retains a prefix and appends the truncation marker
    Then the retained text ends at a scalar boundary
    And its byte length equals the charge and does not exceed the limit
    And the retained text is truncated

  Scenario: An exactly fitting template is admitted
    Given a template budget of 16 bytes
    When the template admits exactly 16 bytes
    Then the template is charged 16 bytes
