@windows
Feature: System entries on Windows
  A Start menu shortcut for the editor, the HKCU Run key for the node and the HKCU Uninstall entry that
  "Apps and features" shows. All per user, no administrator rights.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"
    And I run "install --workload editor"

  Scenario: The entries are made
    Then the editor shortcut exists
    And the node autostart entry exists
    And the uninstall entry exists
    And the editor entries point to version "1.0.0"
    And the node entries point to version "1.0.0"

  Scenario: An update repoints the shortcut and the Run key
    Given the feed is replaced by one at version "2.0.0"
    When I run "update --all"
    Then the editor entries point to version "2.0.0"
    And the node entries point to version "2.0.0"

  Scenario: The node starts from the same path after an update
    Given the Run value of the node is remembered
    And the feed is replaced by one at version "2.0.0"
    When I run "update --all"
    Then the node entries point to version "2.0.0"
    And the Run value of the node is unchanged

  Scenario: Uninstall removes the stable folder of the programs that start at login
    When I run "uninstall --all"
    Then the stable folder is gone

  Scenario: The shortcut starts Taco on the Desktop
    Then the editor shortcut starts in the Desktop folder with no arguments

  Scenario: A repair rewrites a shortcut that starts in the program's folder
    Given the editor shortcut starts in the program's folder
    When I run "repair"
    Then the editor shortcut starts in the Desktop folder with no arguments

  Scenario: An update rewrites a shortcut that starts in the program's folder
    Given the editor shortcut starts in the program's folder
    And the feed is replaced by one at version "2.0.0"
    When I run "update --all"
    Then the editor entries point to version "2.0.0"
    And the editor shortcut starts in the Desktop folder with no arguments

  Scenario: Uninstall removes all three
    When I run "uninstall --all"
    Then the editor shortcut does not exist
    And the node autostart entry does not exist
    And the uninstall entry does not exist
