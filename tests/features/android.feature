Feature: The Android app over adb
  `taco-installer android install` puts the app from the feed on a device that adb sees. adb is not bundled: the
  installer uses the one the user has. A device that has an old build signed with another key is asked about
  before that build is removed, and only the Taco app is ever removed.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"
    And the feed also offers the Android app at version "2.0.0" signed by "release"

  Scenario: Without adb the installer says where to get it
    Given adb is not installed
    When I run "android install"
    Then the command fails
    And the error contains "adb was not found"
    And the error contains "https://developer.android.com/tools/releases/platform-tools"

  Scenario: The app is installed on the only device and the person is told to pair it
    Given a fake adb sees the device "SERIAL1" in the state "device" named "Example_Tablet"
    When I run "android install"
    Then the command succeeds
    And the device "SERIAL1" has the app version "2.0.0"
    And the device "SERIAL1" has the app signed by "release"
    And the output contains "pairing screen"

  Scenario: An older app is updated in place
    Given a fake adb sees the device "SERIAL1" in the state "device" named "Example_Tablet"
    And the device "SERIAL1" has the app "1.0.0" signed by "release"
    When I run "android install"
    Then the command succeeds
    And the output contains "has the app 1.0.0; the feed has 2.0.0"
    And the device "SERIAL1" has the app version "2.0.0"

  Scenario: An old debug build is not removed without a yes
    Given a fake adb sees the device "SERIAL1" in the state "device" named "Example_Tablet"
    And the device "SERIAL1" has the app "0.9.0" signed by "debug"
    When I run "android install"
    Then the command fails
    And the error contains "signed with another key"
    And the error contains "Only pl.taco.editor is removed"
    And the device "SERIAL1" has the app signed by "debug"
    And adb was not asked to uninstall anything

  Scenario: With --allow-uninstall the old build is replaced and nothing else is touched
    Given a fake adb sees the device "SERIAL1" in the state "device" named "Example_Tablet"
    And the device "SERIAL1" has the app "0.9.0" signed by "debug"
    When I run "android install --allow-uninstall"
    Then the command succeeds
    And the device "SERIAL1" has the app signed by "release"
    And the device "SERIAL1" has the app version "2.0.0"
    And adb was asked only about the Taco app

  Scenario: A device that has not allowed this computer is explained
    Given a fake adb sees the device "SERIAL1" in the state "unauthorized" named "Example_Tablet"
    When I run "android install"
    Then the command fails
    And the error contains "Allow USB debugging"
    And the device "SERIAL1" has no app

  Scenario: With several devices one is named
    Given a fake adb sees the device "SERIAL1" in the state "device" named "Example_Tablet"
    And a fake adb sees the device "SERIAL2" in the state "device" named "Example_Phone"
    When I run "android install"
    Then the command fails
    And the error contains "--device"
    And the device "SERIAL1" has no app
    When I run "android install --device SERIAL2"
    Then the command succeeds
    And the device "SERIAL2" has the app version "2.0.0"
    And the device "SERIAL1" has no app

  Scenario: The devices and the app version on each are listed
    Given a fake adb sees the device "SERIAL1" in the state "device" named "Example_Tablet"
    And the device "SERIAL1" has the app "1.0.0" signed by "release"
    When I run "android list"
    Then the command succeeds
    And the output contains "SERIAL1"
    And the output contains "app 1.0.0"
