Feature: The Rust workload
  rust-analyzer goes on the PATH through a launcher, which is where the editor and the node look for it. The
  installer does not install rustup or cargo; it says how to get them when they are missing.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"
    And the feed also offers the rust workload at version "2026.1.0"

  Scenario: Without cargo the installer says where to get it
    Given no Rust toolchain is installed
    When I run "install --workload rust"
    Then the command succeeds
    And the package "rust-analyzer" is installed at version "2026.1.0"
    And the rust-analyzer launcher exists
    And the error contains "cargo was not found"
    And the error contains "https://rustup.rs"

  Scenario: With cargo there is nothing to add
    Given a Rust toolchain is installed
    When I run "install --workload rust"
    Then the command succeeds
    And the rust-analyzer launcher exists
    And the error does not contain "cargo was not found"

  Scenario: Removing rust-analyzer removes the launcher
    Given no Rust toolchain is installed
    And I run "install --workload rust"
    When I run "modify --remove rust-analyzer"
    Then the command succeeds
    And the rust-analyzer launcher does not exist
