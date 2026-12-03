Feature: The editor is closed before it is switched, repaired or removed
  Replacing the files of the editor while it runs does not work on Windows and surprises the person on Linux.
  The installer looks for a running program of the installed editor, says so and changes nothing. After the
  editor is closed the same command goes through.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"
    And I run "install --workload editor"
    And the editor of version "1.0.0" is running

  Scenario: An update waits for the editor to close
    Given the feed is replaced by one at version "2.0.0"
    When I run "update --all"
    Then the command fails
    And the error contains "taco-editor is running"
    And the error contains "close it and try again"
    And the package "taco-editor" is installed at version "1.0.0"
    And the package "taco-node" is installed at version "1.0.0"
    When the editor is closed
    And I run "update --all"
    Then the command succeeds
    And the package "taco-editor" is installed at version "2.0.0"

  Scenario: Installing another package does not touch the editor
    Given the feed also offers "example-tool" at version "1.0.0"
    When I run "install --package example-tool"
    Then the command succeeds
    And the package "example-tool" is installed at version "1.0.0"
    And the package "taco-editor" is installed at version "1.0.0"

  Scenario: Removing the editor waits for it to close
    When I run "modify --remove taco-editor"
    Then the command fails
    And the error contains "taco-editor is running"
    And the package "taco-editor" is installed at version "1.0.0"

  Scenario: Uninstalling waits for the editor to close
    When I run "uninstall --all"
    Then the command fails
    And the error contains "taco-editor is running"
    And the package "taco-node" is installed at version "1.0.0"
    When the editor is closed
    And I run "uninstall --all"
    Then the command succeeds
    And the install folder holds no packages and no state

  Scenario: Repair waits for the editor to close
    When I run "repair"
    Then the command fails
    And the error contains "taco-editor is running"
