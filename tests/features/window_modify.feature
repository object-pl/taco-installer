@window
Feature: The Modify screen
  Workloads and single components are ticked, the download and disk size are shown before anything starts,
  and the install location can be chosen while nothing is installed.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"

  Scenario: Ticking a workload installs its packages
    Given the window is open
    When I wait until I see "Feed of stable"
    And I select the tab "Modify"
    And I tick "editor"
    Then I see "Download"
    And I see "taco-editor 1.0.0"
    And I see "taco-node 1.0.0"
    When I press "Install"
    And I wait until I see "Finished"
    Then the package "taco-editor" is installed at version "1.0.0"
    And the package "taco-node" is installed at version "1.0.0"

  Scenario: Single components are ticked on the second tab
    Given the window is open
    When I wait until I see "Feed of stable"
    And I select the tab "Modify"
    And I select the tab "Individual components"
    And I tick "taco-node"
    And I press "Install"
    And I wait until I see "Finished"
    Then the package "taco-node" is installed at version "1.0.0"
    And the package "taco-editor" is not installed

  Scenario: A component that another one needs is shown as a dependency
    Given the feed also offers "example-tool" at version "1.0.0" depending on "taco-node"
    And the window is open
    When I wait until I see "Feed of stable"
    And I select the tab "Available"
    And I press "Install example-tool"
    Then the tab "Modify" is selected
    And I see "taco-node 1.0.0"
    And I see "needed by another package"
    And I see "example-tool 1.0.0"

  Scenario: Unticking an installed component removes it
    Given the editor workload is installed
    And the window is open
    When I wait until I see "Taco node"
    And I press "Modify Taco node"
    And I select the tab "Individual components"
    And I untick "taco-node"
    Then I see "Removes taco-node"
    When I press "Apply changes"
    And I wait until I see "Finished"
    Then the package "taco-node" is not installed
    And the package "taco-editor" is installed at version "1.0.0"

  Scenario: Nothing ticked differently says so
    Given the editor workload is installed
    And the window is open
    When I wait until I see "Taco node"
    And I press "Modify Taco node"
    And I press "Apply changes"
    Then I see "Nothing is changed"

  Scenario: The install location is chosen before the first install
    Given the window is open
    When I wait until I see "Feed of stable"
    And I select the tab "Modify"
    And I type "{tmp}/chosen" into "Install location"
    And I tick "editor"
    And I press "Install"
    And I wait until I see "Finished"
    Then the package "taco-editor" is installed under "{tmp}/chosen"

  Scenario: The install location is fixed once something is installed
    Given the editor workload is installed
    And the window is open
    When I wait until I see "Taco node"
    And I press "Modify Taco node"
    Then I see "Install location"
    And I do not see "Default location"
