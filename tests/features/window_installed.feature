@window
Feature: The Installed and Available screens
  The window opens on the Installed screen, with a card for each installed product, and lists the products
  that are not installed on the Available screen. Every button is named in the accessibility tree.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"

  Scenario: A machine with nothing installed
    Given the window is open
    When I wait until I see "Feed of stable"
    Then the section "Installed" is shown
    And I see "Nothing is installed in this folder yet"
    And the button "Show available products" is shown
    When I select the tab "Available"
    Then the button "Install taco-editor" is shown
    And the button "Install taco-node" is shown
    And I see "Version 1.0.0, download"

  Scenario: Installed products have a card each
    Given the editor workload is installed
    And the window is open
    When I wait until I see "Taco on this computer"
    Then I see "Taco node"
    And I see "Version 1.0.0"
    And I see "Up to date"
    And the button "Modify Taco on this computer" is shown
    And the button "Repair Taco on this computer" is shown
    And the button "Uninstall Taco on this computer" is shown
    And the button "Modify Taco node" is shown
    And the button "Update Taco node to 2.0.0" is not shown

  Scenario: An update is offered and installed from the card
    Given the editor workload is installed
    And the window is open
    And the feed is replaced by one at version "2.0.0"
    When I press "Refresh the feed"
    And I wait until I see "Update available: 2.0.0"
    And I press "Update Taco on this computer to 2.0.0"
    And I wait until I see "Finished"
    Then the package "taco-editor" is installed at version "2.0.0"
    And the package "taco-node" is installed at version "1.0.0"
    And I see "taco-editor 2.0.0: updated 1.0.0 to 2.0.0"
    When I select the tab "Installed"
    And I wait until I see "Version 2.0.0"
    Then the button "Update Taco on this computer to 2.0.0" is not shown

  Scenario: Repair puts back a changed file
    Given the editor workload is installed
    And the file "readme.txt" of "taco-node" "1.0.0" is changed
    And the window is open
    When I wait until I see "Taco node"
    And I press "Repair Taco node"
    And I wait until I see "Checked"
    Then the file "readme.txt" of "taco-node" "1.0.0" is the original

  Scenario: Uninstall asks first
    Given the editor workload is installed
    And the window is open
    When I wait until I see "Taco node"
    And I press "Uninstall Taco node"
    Then I see "Remove Taco node?"
    When I press "Keep it installed"
    Then I do not see "Remove Taco node?"
    And the package "taco-node" is installed at version "1.0.0"
    When I press "Uninstall Taco node"
    And I press "Confirm removal"
    And I wait until I see "Finished"
    Then the package "taco-node" is not installed
    And the package "taco-editor" is installed at version "1.0.0"

  Scenario: Release notes come from the feed
    Given the feed gives "taco-editor" the release notes "https://example.com/releases/1.0.0"
    And the editor workload is installed
    And the window is open
    When I wait until I see "Taco on this computer"
    And I press "Release notes of Taco on this computer"
    Then I see "Release notes: https://example.com/releases/1.0.0"

  Scenario: A feed that cannot be trusted is reported with a retry
    Given the editor workload is installed
    And the feed is signed with another key
    And the window is open
    When I wait until I see "The feed could not be read"
    Then the button "Retry reading the feed" is shown
    And I see "Taco on this computer"

  Scenario: With several updates "Update all" is the action of the screen
    Given the editor workload is installed
    And the window is open
    And the feed is replaced by one at version "2.0.0"
    When I press "Refresh the feed"
    And I wait until I see "Update available: 2.0.0"
    Then the button "Update all" is shown
    When I press "Update all"
    And I wait until I see "Finished"
    Then the package "taco-editor" is installed at version "2.0.0"
    And the package "taco-node" is installed at version "2.0.0"
