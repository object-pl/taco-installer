@window
Feature: The Settings screen
  The channel, the proxy and keeping the downloaded archives are saved in the settings folder, where the command
  line reads them too. Everything the installer installed can be removed from here.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"
    And the window is open

  Scenario: Switching to the preview channel reads the preview feed
    Given the preview feed offers the editor workload at version "1.1.0-preview.1"
    When I wait until I see "Feed of stable"
    And I select the tab "Settings"
    And I choose "Preview"
    Then the saved settings have the channel "preview"
    When I wait until I see "Feed of preview"
    And I select the tab "Available"
    Then I see "Version 1.1.0-preview.1"

  Scenario: The proxy is saved when Enter is pressed
    When I wait until I see "Feed of stable"
    And I select the tab "Settings"
    And I type "http://192.0.2.7:3128" into "Proxy"
    And I press the key "enter"
    Then the saved settings have the proxy "http://192.0.2.7:3128"
    And I see "Settings saved"

  Scenario: Keeping the downloaded archives is saved
    When I wait until I see "Feed of stable"
    And I select the tab "Settings"
    And I tick "Keep downloaded archives"
    Then the saved settings keep the downloads

  Scenario: Remove everything asks first and then removes the packages
    Given the editor workload is installed
    When I wait until I see "Feed of stable"
    And I select the tab "Settings"
    And I press "Remove everything"
    Then the tab "Installed" is selected
    And I see "Remove everything the installer installed?"
    When I press "Confirm removal"
    And I wait until I see "Finished"
    Then the package "taco-editor" is not installed
    And the package "taco-node" is not installed
