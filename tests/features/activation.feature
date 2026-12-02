Feature: The node is started, restarted and stopped for real
  An install starts the node, an update restarts it from the new version, an uninstall stops it. On Linux
  that is a systemd user unit; on Windows it is the autostart program that the tray stands for. These
  scenarios run with activation on, against a stand-in node that keeps running. Its autostart entry has a
  name of its own, so the node of the machine is never touched.

  Background:
    Given a signed stable feed with a node that keeps running at version "1.0.0"

  @windows
  Scenario: Windows starts the node, restarts it on an update and stops it on uninstall
    When I run "install --package taco-node"
    Then the command succeeds
    And the node runs from version "1.0.0"
    Given the feed is replaced by one with the node at version "2.0.0"
    When I run "update taco-node"
    Then the command succeeds
    And the node runs from version "2.0.0"
    When I run "uninstall --all"
    Then the command succeeds
    And the node does not run

  @linux @systemd
  Scenario: Linux runs the node as a systemd user unit
    When I run "install --package taco-node"
    Then the command succeeds
    And the node unit file exists
    And the node unit is active
    And the node runs from version "1.0.0"
    Given the feed is replaced by one with the node at version "2.0.0"
    When I run "update taco-node"
    Then the command succeeds
    And the node unit is active
    And the node runs from version "2.0.0"
    When I run "uninstall --all"
    Then the command succeeds
    And the node unit is inactive
    And the node unit file does not exist
    And the node does not run
