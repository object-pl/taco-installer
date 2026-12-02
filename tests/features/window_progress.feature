@window
Feature: The Progress screen
  Each package has a row with its own bar. The job can be cancelled, a failure is shown with its reason, and
  a job that waits for the editor to close offers Retry.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"

  Scenario: A download can be cancelled
    Given the feed also offers the big package "big-pack", which downloads slowly
    And the window is open
    When I wait until I see "Feed of stable"
    And I select the tab "Available"
    And I press "Install big-pack"
    And I press "Install"
    And I wait until I see "downloading"
    And I press "Cancel the operation"
    And I wait until I see "Cancelled"
    Then the package "big-pack" is not installed
    And I see "unchanged"

  Scenario: A wrong checksum is refused and the reason is shown
    Given the checksum of "taco-node" in the feed is wrong
    And the window is open
    When I wait until I see "Feed of stable"
    And I select the tab "Available"
    And I press "Install taco-node"
    And I press "Install"
    And I wait until I see "checksum mismatch"
    Then the package "taco-node" is not installed
    And the button "Retry after closing Taco" is not shown

  Scenario: An update waits for the editor and goes on after Retry
    Given the editor workload is installed
    And the editor of version "1.0.0" is running
    And the feed is replaced by one at version "2.0.0"
    And the window is open
    When I wait until I see "Taco on this computer"
    And I press "Refresh the feed"
    And I wait until I see "Update available: 2.0.0"
    And I press "Update Taco on this computer to 2.0.0"
    And I wait until I see "is running"
    Then the button "Retry after closing Taco" is shown
    And the package "taco-editor" is installed at version "1.0.0"
    When the editor is closed
    And I press "Retry after closing Taco"
    And I wait until I see "Finished"
    Then the package "taco-editor" is installed at version "2.0.0"

  Scenario: The Installed screen warns while the editor runs
    Given the editor workload is installed
    And the editor of version "1.0.0" is running
    And the window is open
    When I wait until I see "Taco is running"
    Then I see "Updates of the editor wait until it is closed"
