Feature: Uninstall and modify
  Uninstall removes the packages and their system entries. The settings and the keys of the group stay
  unless the command says otherwise.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"
    And settings exist in the configuration folder
    And I run "install --workload editor"

  Scenario: Uninstall keeps the settings
    When I run "uninstall --all"
    Then the command succeeds
    And the package "taco-editor" is not installed
    And the install folder holds no packages and no state
    And the editor shortcut does not exist
    And the node autostart entry does not exist
    And the settings file still exists

  Scenario: Uninstall with --remove-settings removes them too
    When I run "uninstall --all --remove-settings"
    Then the command succeeds
    And the install folder holds no packages and no state
    And the settings file is gone

  Scenario: Modify removes one package and keeps the rest
    When I run "modify --remove taco-node"
    Then the command succeeds
    And the package "taco-node" is not installed
    And the package "taco-editor" is installed at version "1.0.0"
    And the node autostart entry does not exist
    And the editor shortcut exists

  Scenario: A package that another one needs is not removed
    Given the feed also offers "node-runtime" at version "20.0.0"
    And the feed also offers "example-tool" at version "1.0.0" depending on "node-runtime"
    And I run "install --package example-tool"
    When I run "modify --remove node-runtime"
    Then the command fails
    And the error contains "needed by"
    And the package "node-runtime" is installed at version "20.0.0"
    When I run "modify --remove example-tool"
    Then the command succeeds
    And the package "example-tool" is not installed
    And the package "node-runtime" is not installed
