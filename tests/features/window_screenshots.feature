@window @screenshots
Feature: Screenshots of every screen
  A picture of each screen, written when TACO_SCREENSHOTS names a folder. They are taken from the Windows VM with
  the real renderer and committed to docs/screenshots. The data is a fake feed.

  Scenario: Each screen
    Given a signed stable feed with the editor workload at version "1.0.0"
    And the editor workload is installed
    And the feed is replaced by one at version "1.1.0"
    And the feed gives "taco-editor" the release notes "https://example.com/releases/1.1.0"
    And the feed also offers "agent-kilo" at version "0.4.0" depending on "taco-node"
    And the window is open
    When I wait until I see "Taco on this computer"
    And I press "Refresh the feed"
    And I wait until I see "Update available: 1.1.0"
    And I take the screenshot "installed"
    And I select the tab "Available"
    And I take the screenshot "available"
    And I press "Install agent-kilo"
    And I wait until I see "agent-kilo 0.4.0"
    And I take the screenshot "modify-workloads"
    And I select the tab "Individual components"
    And I take the screenshot "modify-components"
    And I select the tab "Settings"
    And I take the screenshot "settings"
    And I select the tab "Installed"
    And I press "Uninstall Taco node"
    And I take the screenshot "confirm"
    And I press "Keep it installed"
    And I press "Update Taco on this computer to 1.1.0"
    And I wait until I see "Finished"
    And I take the screenshot "progress-finished"
