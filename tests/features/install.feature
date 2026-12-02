Feature: Installing from the signed feed
  The installer reads the signed feed, resolves workloads and dependencies, and installs each package
  into its own versioned folder. Nothing is installed from a feed that fails its checks.

  Background:
    Given a clean machine

  Scenario: The editor workload installs from a signed local feed
    Given a signed stable feed with the editor workload at version "1.0.0"
    When I run "install --workload editor"
    Then the command succeeds
    And the package "taco-editor" is installed at version "1.0.0"
    And the package "taco-node" is installed at version "1.0.0"
    And the output contains "installed taco-editor 1.0.0"

  Scenario: Installing again changes nothing
    Given a signed stable feed with the editor workload at version "1.0.0"
    And I run "install --workload editor"
    When I run "install --workload editor"
    Then the command succeeds
    And the output contains "installed already"

  Scenario: A single package comes with the packages it depends on
    Given a signed stable feed with the editor workload at version "1.0.0"
    And the feed also offers "node-runtime" at version "20.0.0"
    And the feed also offers "agent-kilo" at version "1.0.0" depending on "node-runtime"
    When I run "install --package agent-kilo"
    Then the command succeeds
    And the package "agent-kilo" is installed at version "1.0.0"
    And the package "node-runtime" is installed at version "20.0.0"
    And the package "taco-editor" is not installed

  Scenario: A workload or a package that the feed does not have is refused
    Given a signed stable feed with the editor workload at version "1.0.0"
    When I run "install --workload nonsense"
    Then the command fails
    And the error contains "no workload"
    When I run "install --package nonsense"
    Then the command fails
    And the error contains "no package"

  Scenario: The list shows what is installed and what the feed offers
    Given a signed stable feed with the editor workload at version "1.0.0"
    And the feed also offers "rust-analyzer" at version "2026.1.0"
    When I run "list"
    Then the output contains "nothing is installed"
    When I run "install --workload editor"
    And I run "list"
    Then the output contains "taco-editor 1.0.0"
    And the output contains "taco-node 1.0.0"
    When I run "list --available"
    Then the output contains "rust-analyzer 2026.1.0 - available"
    And the output contains "taco-editor 1.0.0 - installed"

  Scenario: The Android command says that it comes later
    When I run "android install"
    Then the command fails
    And the error contains "phase I3"
