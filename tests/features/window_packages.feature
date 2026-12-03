@window
Feature: Android devices and the Kilo agent in the window
  The Installed screen has a card for each device that adb sees, with the app version and a button to install
  or update it. When Kilo is ticked on the Modify screen, the window asks for the server and the model before it
  installs anything. adb is not bundled, so the window says where to get it when it is missing.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"
    And the feed also offers the Android app at version "2.0.0" signed by "release"

  Scenario: A connected device gets a card and the app is installed from it
    Given a fake adb sees the device "SERIAL1" in the state "device" named "Example_Tablet"
    And the window is open
    When I wait until I see "The Taco app is not installed"
    Then I see "Example Tablet (SERIAL1)"
    And the accessibility audit is clean
    And the screen follows the design system
    When I press "Install the app on Example Tablet (SERIAL1)"
    And I wait until I see "pairing screen"
    Then the device "SERIAL1" has the app version "2.0.0" signed by "release"

  Scenario: An old debug build is replaced only after the question
    Given a fake adb sees the device "SERIAL1" in the state "device" named "Example_Tablet"
    And the device "SERIAL1" has the app "0.9.0" signed by "debug"
    And the window is open
    When I wait until I see "Taco app 0.9.0"
    And I press "Update the app on Example Tablet (SERIAL1)"
    And I wait until I see "signed with another key"
    Then the device "SERIAL1" has the app version "0.9.0" signed by "debug"
    When I press "Keep the old app on the device"
    Then I do not see "signed with another key"
    When I press "Update the app on Example Tablet (SERIAL1)"
    And I wait until I see "signed with another key"
    And I press "Uninstall the old app on Example Tablet (SERIAL1) and install the new one"
    And I wait until I see "removed the old build"
    Then the device "SERIAL1" has the app version "2.0.0" signed by "release"

  Scenario: A device that has not allowed this computer is explained
    Given a fake adb sees the device "SERIAL1" in the state "unauthorized" named "Example_Tablet"
    And the window is open
    When I wait until I see "has not allowed this computer"
    Then the button "Install the app on Example Tablet (SERIAL1)" is not shown
    And the device "SERIAL1" has no app

  Scenario: Without adb the window says where to get it
    Given the window is open
    When I wait until I see "adb was not found"
    Then I see "https://developer.android.com/tools/releases/platform-tools"
    And the button "Open the download page of the Android platform-tools" is shown
    And the button "Check for Android devices again" is shown

  Scenario: Kilo asks for a server and a model before anything is installed
    Given the feed also offers the agents at version "0.5.0"
    And the window is open
    When I wait until I see "Feed of stable"
    And I select the tab "Modify"
    And I tick "agents"
    Then I see "Kilo agent"
    When I press "Install"
    Then I see "Kilo needs a server and a model first"
    And the package "node-runtime" is not installed
    When I type "http://192.0.2.10:8000/v1" into "Kilo server address"
    And I type "demo-model" into "Kilo model id"
    And I press "Install"
    And I wait until I see "Finished"
    Then the package "agent-kilo" is installed at version "0.5.0"
    And the node settings have the agent kind "kilo"

  Scenario: Without Kilo ticked no server is asked for
    Given the feed also offers the agents at version "0.5.0"
    And the window is open
    When I wait until I see "Feed of stable"
    And I select the tab "Modify"
    And I select the tab "Individual components"
    And I tick "node-runtime"
    Then I do not see "Kilo agent"
    When I press "Install"
    And I wait until I see "Finished"
    Then the package "node-runtime" is installed at version "22.0.0"
    And the node settings do not have the agent kind "kilo"

  Scenario: The Taco agent asks for a provider, an endpoint and a model before anything is installed
    Given the feed also offers the Taco agent at version "0.7.0"
    And the window is open
    When I wait until I see "Feed of stable"
    And I select the tab "Modify"
    And I select the tab "Individual components"
    And I tick "taco-agent"
    Then I see "Taco agent"
    And I see "Taco agent provider"
    When I press "Install"
    Then I see "The Taco agent needs a server and a model first"
    And the package "taco-agent" is not installed
    When I type "http://192.0.2.10:8000/v1" into "Taco agent server address"
    And I type "demo-model" into "Taco agent model id"
    And I type "65536" into "Taco agent context tokens (optional)"
    And I press "Install"
    And I wait until I see "Finished"
    Then the package "taco-agent" is installed at version "0.7.0"
    And the node settings have the Taco agent kind with the arguments "--endpoint http://192.0.2.10:8000/v1 --model demo-model --context-tokens 65536"
    And the package "node-runtime" is not installed

  Scenario: The Taco agent context size must be a number
    Given the feed also offers the Taco agent at version "0.7.0"
    And the window is open
    When I wait until I see "Feed of stable"
    And I select the tab "Modify"
    And I select the tab "Individual components"
    And I tick "taco-agent"
    And I type "http://192.0.2.10:8000/v1" into "Taco agent server address"
    And I type "demo-model" into "Taco agent model id"
    And I type "many" into "Taco agent context tokens (optional)"
    And I press "Install"
    Then I see "must be a whole number of tokens"
    And the package "taco-agent" is not installed
