Feature: Python message interpolation
  Python callers may pass a template and positional arguments, a mapping, or a
  non-string message. The record's message is the final text produced once on
  the caller, and disabled calls do no message work.

  Scenario: Percent arguments reach a real handler
    Given an enabled logger with a temporary file handler
    When the caller logs "user %s" with argument "Ada"
    And the handler is drained
    Then the emitted message is "user Ada"

  Scenario: Disabled calls do not convert arguments
    Given a logger below its configured threshold
    When the caller submits a message with a raising conversion hook
    Then the call returns None and the hook was not invoked

  Scenario: A failed conversion is contained
    Given an enabled logger with a temporary file handler
    When a message conversion raises an ordinary exception
    And the handler is drained
    Then the emitted message is "<message formatting failed>"
    And the formatting error counter increases once

  Scenario: Brace mapping interpolation reaches a real handler
    Given an enabled logger with a temporary file handler
    When the caller logs "{user} scored {score}" with mapping {"user": "Ada", "score": 3} in brace style
    And the handler is drained
    Then the emitted message is "Ada scored 3"

  Scenario: An overflowing Unicode message is truncated deterministically
    Given an enabled logger with a temporary file handler
    When the caller logs a percent message one byte over the output limit
    And the handler is drained
    Then the emitted message fits the output limit and ends with the truncation marker
    And the truncation counter increases once
