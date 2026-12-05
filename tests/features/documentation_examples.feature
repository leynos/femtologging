Feature: Published first-run examples
  A newcomer copies the first example from the README or the users' guide
  and expects it to run and print what the document shows.

  Scenario Outline: A first-run example prints its documented output
    Given the published example "<example>"
    When I run it in a fresh interpreter
    Then it exits successfully
    And it prints the output published as "<example>-output"

    Examples:
      | example             |
      | readme-quick-start  |
      | guide-first-message |

  Scenario Outline: A migrated picologging workflow retains its output
    A reader who followed the migration guide ends with a working workflow,
    not only a translated snippet.

    Given the published example "<example>"
    When I run it in a fresh interpreter
    Then it exits successfully
    And it prints the output published as "<example>-output"

    Examples:
      | example                           |
      | picologging-after-message         |
      | picologging-after-config-boundary |
      | picologging-after-shutdown        |
      | picologging-after-drops           |

  Scenario Outline: A published message example runs
    Given the published example "<example>"
    When I run it in a fresh interpreter
    Then it exits successfully

    Examples:
      | example                 |
      | guide-message-arguments |
      | guide-message-limits    |
