Feature: The installer updates itself before it updates anything else
  The feed may carry an installer block. When it names a newer version than the program that runs, the
  installer package is installed next to the old one and the command goes on in the new program. A feed
  without the block is fine.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"
    And I run "install --workload editor"

  Scenario: A newer installer is installed and takes over the update
    Given the feed is replaced by one at version "2.0.0"
    And the feed offers the installer at version "99.0.0"
    When I run "update --all"
    Then the command succeeds
    And the error contains "the installer updated itself to 99.0.0"
    And the installer package is installed at version "99.0.0"
    And the installer entries exist
    And the package "taco-editor" is installed at version "2.0.0"

  Scenario: A feed without an installer block updates the packages only
    Given the feed is replaced by one at version "2.0.0"
    When I run "update --all"
    Then the command succeeds
    And the installer package is not installed
    And the package "taco-editor" is installed at version "2.0.0"

  Scenario: An installer that is not newer is left alone
    Given the feed offers the installer at version "0.0.1"
    When I run "update --all"
    Then the command succeeds
    And the installer package is not installed
