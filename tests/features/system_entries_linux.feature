@linux
Feature: System entries on Linux
  A launcher in ~/.local/bin, a .desktop file for the editor and a systemd user unit for the node, all
  per user. They point into the folder of the installed version and move with an update or a rollback.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"
    And I run "install --workload editor"

  Scenario: The entries are made
    Then the launcher "taco" prints "taco 1.0.0"
    And the launcher "taco-node" prints "taco-node 1.0.0"
    And the desktop file says "Name=Taco"
    And the desktop file says "Terminal=false"
    And the unit file says "WantedBy=default.target"
    And the unit file says "Restart=on-failure"
    And the editor entries point to version "1.0.0"
    And the node entries point to version "1.0.0"

  Scenario: The node service runs on the group of this device and waits until there is one
    Then the unit file says "run --group-dir"
    And the unit file says "/node"
    And the unit file says "ConditionPathExists="
    And the unit file says "/node/group.state"

  Scenario: An update repoints them and a rollback points them back
    Given the feed is replaced by one at version "2.0.0"
    When I run "update --all"
    Then the launcher "taco" prints "taco 2.0.0"
    And the node entries point to version "2.0.0"
    When I run "rollback taco-editor"
    Then the launcher "taco" prints "taco 1.0.0"

  Scenario: Uninstall removes them
    When I run "uninstall --all"
    Then the launcher "taco" is gone
    And the launcher "taco-node" is gone
