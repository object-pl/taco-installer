@linux
Feature: What starts the node on Linux
  A desktop session starts the tray through an autostart file. A machine without a graphical session (an ssh install)
  gets a systemd user unit that runs the node without a window. Never both. `--node-service` chooses.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"

  Scenario: Without a graphical session the node is a systemd user unit
    Given the node service is "auto"
    When I run "install --workload editor"
    Then the node unit exists
    And the node unit says "run --group-dir"
    And the node unit says "Restart=on-failure"
    And the node unit says "WantedBy=default.target"
    And the node unit says "ConditionPathExists="
    And the tray autostart file does not exist

  Scenario: In a desktop session the tray starts through the autostart file
    Given the node service is "auto"
    And the environment variable "WAYLAND_DISPLAY" is set to "wayland-0"
    When I run "install --workload editor"
    Then the tray autostart file exists
    And the node unit does not exist

  Scenario: A session type of x11 is a desktop session too
    Given the node service is "auto"
    And the environment variable "XDG_SESSION_TYPE" is set to "x11"
    When I run "install --workload editor"
    Then the tray autostart file exists
    And the node unit does not exist

  Scenario: The flag overrides the session
    Given the node service is "systemd"
    And the environment variable "WAYLAND_DISPLAY" is set to "wayland-0"
    When I run "install --workload editor"
    Then the node unit exists
    And the tray autostart file does not exist

  Scenario: None leaves the node to be started by hand
    Given the node service is "none"
    When I run "install --workload editor"
    Then the node unit does not exist
    And the tray autostart file does not exist
    And the launcher "taco-node" prints "taco-node 1.0.0"

  Scenario: An update repoints the unit
    Given the node service is "systemd"
    And I run "install --workload editor"
    And the feed is replaced by one at version "2.0.0"
    When I run "update --all"
    Then the node unit says "taco-node/2.0.0"
    And the tray autostart file does not exist

  Scenario: A switch to another mode removes the entry of the old one
    Given the node service is "systemd"
    And I run "install --workload editor"
    And the feed is replaced by one at version "2.0.0"
    And the node service is "autostart"
    When I run "update --all"
    Then the tray autostart file exists
    And the node unit does not exist

  Scenario: Uninstall removes the unit
    Given the node service is "systemd"
    And I run "install --workload editor"
    When I run "uninstall --all"
    Then the node unit does not exist
