Feature: Checks on the feed
  The feed is signed with Ed25519, expires, and may not be older than one already seen.
  The installer installs nothing from a feed that fails one of these.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"

  Scenario: A feed signed with another key is refused
    Given the feed is signed with another key
    When I run "install --workload editor"
    Then the command fails
    And the error contains "signature"
    And the package "taco-editor" is not installed

  Scenario: An expired feed is refused
    Given the feed has expired
    When I run "install --workload editor"
    Then the command fails
    And the error contains "expired"
    And the package "taco-editor" is not installed

  Scenario: A feed older than the newest one seen is refused
    Given the feed is replaced by one at version "2.0.0"
    And I run "list --available"
    When the feed is replaced by an older one at version "1.0.0"
    And I run "install --workload editor"
    Then the command fails
    And the error contains "older"
    And the package "taco-editor" is not installed

  Scenario: A feed that was only fetched, not installed from, still counts as seen
    Given I run "list --available"
    When the feed is replaced by an older one at version "1.0.0"
    And I run "list --available"
    Then the command fails
    And the error contains "older"
