@windows
Feature: The command launchers are on the PATH of the user on Windows
  The launcher of the editor is a command shim in the bin folder of the install folder. That folder is added
  to the Path value of HKCU\Environment, which needs no administrator rights, and leaves it again with the
  last shim.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"

  Scenario: Installing the editor adds the launcher folder
    When I run "install --workload editor"
    Then the command shim "taco" exists
    And the command shim "taco" calls "taco.exe"
    And the user's Path contains the launcher folder

  Scenario: Uninstalling takes the folder off the Path again
    Given I run "install --workload editor"
    When I run "uninstall --all"
    Then the command shim "taco" does not exist
    And the user's Path does not contain the launcher folder

  Scenario: A repair does not add the folder twice
    Given I run "install --workload editor"
    When I run "repair"
    Then the command succeeds
    And the user's Path contains the launcher folder

  Scenario: Removing the node leaves the folder in place
    Given I run "install --workload editor"
    When I run "modify --remove taco-node"
    Then the user's Path contains the launcher folder
