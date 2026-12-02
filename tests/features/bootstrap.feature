Feature: The bootstrapper installs the installer and starts it
  taco-setup (TacoSetup.exe on Windows) reads the signed feed, checks it, puts the installer package into the
  install folder and starts the window. It installs nothing else.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"

  Scenario: The installer package is installed and nothing else
    Given the feed offers the installer at version "0.3.0"
    When I run the bootstrapper with "--no-start"
    Then the command succeeds
    And the installer package is installed at version "0.3.0"
    And the installer entries exist
    And the package "taco-editor" is not installed

  @windows
  Scenario: Apps and features lists the product
    Given the feed offers the installer at version "0.3.0"
    When I run the bootstrapper with "--no-start"
    Then the uninstall entry exists

  @linux
  Scenario: The window is started with the options of the setup
    Given the feed offers the installer at version "0.3.0"
    And the window program records how it is started
    When I run the bootstrapper with "--quiet"
    Then the command succeeds
    And the window program was started with "--root"
    And the window program was started with "--feed-url"

  Scenario: The installer that was installed can install the editor
    Given the feed offers the installer at version "0.3.0"
    And I run the bootstrapper with "--no-start"
    When I run "install --workload editor"
    Then the command succeeds
    And the package "taco-editor" is installed at version "1.0.0"

  Scenario: A feed signed with another key is refused and nothing is installed
    Given the feed offers the installer at version "0.3.0"
    And the feed is signed with another key
    When I run the bootstrapper with "--no-start"
    Then the command fails
    And the installer package is not installed

  Scenario: A feed without an installer block is reported
    When I run the bootstrapper with "--no-start"
    Then the command fails
    And the error contains "no installer"
    And the installer package is not installed

  # The installer that runs from the install folder cannot delete its own program while it runs, so the folder is
  # removed by a detached command a few seconds later.
  @windows
  Scenario: The installed installer uninstalls everything, itself included
    Given the feed offers the installer at version "0.3.0"
    And I run the bootstrapper with "--no-start"
    When I run the installed installer with "uninstall --all"
    Then the command succeeds
    And the install folder is removed within a few seconds
