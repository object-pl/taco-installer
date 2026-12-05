@linux
Feature: System entries on Linux
  A launcher in ~/.local/bin, a .desktop file with its icons for the editor and an autostart file for the node,
  all per user. They point into the folder of the installed version and move with an update or a rollback.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"
    And I run "install --workload editor"

  Scenario: The entries are made
    Then the launcher "taco" prints "taco 1.0.0"
    And the launcher "taco-node" prints "taco-node 1.0.0"
    And the desktop file says "Name=Taco"
    And the desktop file says "Terminal=false"
    And the autostart file says "Name=Taco node"
    And the editor entries point to version "1.0.0"
    And the node entries point to version "1.0.0"

  Scenario: The editor launcher is found by the window of the editor
    Then the desktop file says "StartupWMClass=pl.taco.editor"
    And the desktop file says "Icon=taco"
    And the desktop file says "MimeType=inode/directory;"
    And the desktop file says " %F"
    And the icon "hicolor/48x48/apps/taco.png" is installed

  Scenario: The tray starts at login like the tray's own menu entry does
    Then the autostart file says "taco-tray"
    And the autostart file says "Terminal=false"

  Scenario: An update repoints them and a rollback points them back
    Given the feed is replaced by one at version "2.0.0"
    When I run "update --all"
    Then the launcher "taco" prints "taco 2.0.0"
    And the node entries point to version "2.0.0"
    When I run "rollback taco-editor"
    Then the launcher "taco" prints "taco 1.0.0"

  Scenario: Uninstall removes them and leaves the settings
    When I run "uninstall --all"
    Then the launcher "taco" is gone
    And the launcher "taco-node" is gone
    And the desktop file is gone
    And the autostart file is gone
    And the icon "hicolor/48x48/apps/taco.png" is not installed
