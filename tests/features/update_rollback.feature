Feature: Update and roll back
  An update writes the new version next to the old one and switches over when it is complete.
  The version before stays until the next update, as the rollback.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"
    And I run "install --workload editor"

  Scenario: Update switches to the new version and keeps the old one
    Given the feed is replaced by one at version "2.0.0"
    When I run "update --all"
    Then the command succeeds
    And the package "taco-editor" is installed at version "2.0.0"
    And the package "taco-editor" has the previous version "1.0.0"
    And the package "taco-node" is installed at version "2.0.0"
    And the folder of "taco-editor" "1.0.0" exists
    And the editor entries point to version "2.0.0"

  Scenario: Update of one package leaves the others
    Given the feed is replaced by one at version "2.0.0"
    When I run "update taco-editor"
    Then the package "taco-editor" is installed at version "2.0.0"
    And the package "taco-node" is installed at version "1.0.0"

  Scenario: Update with nothing new says so
    When I run "update --all"
    Then the command succeeds
    And the output contains "up to date"

  Scenario: Rollback returns to the previous version and a second one goes forward again
    Given the feed is replaced by one at version "2.0.0"
    And I run "update --all"
    When I run "rollback taco-editor"
    Then the command succeeds
    And the package "taco-editor" is installed at version "1.0.0"
    And the package "taco-editor" has the previous version "2.0.0"
    And the editor entries point to version "1.0.0"
    When I run "rollback taco-editor"
    Then the package "taco-editor" is installed at version "2.0.0"

  Scenario: Only the current and the previous version stay on disk
    Given the feed is replaced by one at version "2.0.0"
    And I run "update --all"
    And the feed is replaced by one at version "3.0.0"
    When I run "update --all"
    Then the folder of "taco-editor" "1.0.0" does not exist
    And the folder of "taco-editor" "2.0.0" exists
    And the folder of "taco-editor" "3.0.0" exists

  Scenario: A package that has never been updated has nothing to roll back to
    When I run "rollback taco-node"
    Then the command fails
    And the error contains "no previous version"
