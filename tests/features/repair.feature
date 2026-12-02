Feature: Repair
  Repair checks every file of the installed versions against the checksums kept at install time and
  downloads again what differs. It also makes the system entries again.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"
    And I run "install --workload editor"

  Scenario: A changed and a deleted file come back
    Given the file "readme.txt" of "taco-editor" "1.0.0" is changed
    And the file "readme.txt" of "taco-node" "1.0.0" is deleted
    When I run "repair"
    Then the command succeeds
    And the output contains "repaired 2"
    And the file "readme.txt" of "taco-editor" "1.0.0" is the original
    And the file "readme.txt" of "taco-node" "1.0.0" is the original

  Scenario: Repair of an intact install changes nothing
    When I run "repair"
    Then the command succeeds
    And the output contains "repaired 0"

  Scenario: A deleted shortcut comes back
    Given the editor shortcut is deleted
    When I run "repair"
    Then the editor shortcut exists
