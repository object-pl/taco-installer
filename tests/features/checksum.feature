Feature: A package with a wrong checksum
  The installer downloads a package, compares its sha256 with the feed, and refuses it when they differ.
  An update that fails leaves the version that is installed exactly as it was.

  Scenario: A wrong checksum on a first install installs nothing
    Given a signed stable feed with the editor workload at version "1.0.0"
    And the checksum of "taco-node" in the feed is wrong
    When I run "install --workload editor"
    Then the command fails
    And the error contains "checksum mismatch"
    And the package "taco-editor" is not installed
    And the package "taco-node" is not installed
    And the folder of "taco-editor" "1.0.0" does not exist

  Scenario: A wrong checksum in an update keeps the previous install intact
    Given a signed stable feed with the editor workload at version "1.0.0"
    And I run "install --workload editor"
    And the feed is replaced by one at version "2.0.0"
    And the checksum of "taco-node" in the feed is wrong
    When I run "update --all"
    Then the command fails
    And the error contains "checksum mismatch"
    And the package "taco-editor" is installed at version "1.0.0"
    And the package "taco-node" is installed at version "1.0.0"
    And the folder of "taco-editor" "2.0.0" does not exist
    And the editor entries point to version "1.0.0"
    And the node entries point to version "1.0.0"
