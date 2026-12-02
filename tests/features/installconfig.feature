Feature: taco.installconfig
  The workloads, the single packages and the channel of a machine are written to a file that sets up
  another machine the same way.

  Scenario: Export, uninstall and import give the same machine
    Given a signed stable feed with the editor workload at version "1.0.0"
    And the feed also offers "node-runtime" at version "20.0.0"
    And the feed also offers "agent-kilo" at version "1.0.0" depending on "node-runtime"
    And I run "install --workload editor --package agent-kilo"
    When I run "export taco.installconfig"
    Then the command succeeds
    And the file "taco.installconfig" lists the workload "editor"
    And the file "taco.installconfig" lists the package "agent-kilo"
    And the file "taco.installconfig" does not list the package "node-runtime"
    And the file "taco.installconfig" does not list the package "taco-editor"
    When I run "uninstall --all"
    And I run "install --config taco.installconfig --quiet"
    Then the command succeeds
    And the package "taco-editor" is installed at version "1.0.0"
    And the package "taco-node" is installed at version "1.0.0"
    And the package "agent-kilo" is installed at version "1.0.0"
    And the package "node-runtime" is installed at version "20.0.0"

  Scenario: A config file that does not exist is an error
    Given a signed stable feed with the editor workload at version "1.0.0"
    When I run "install --config missing.installconfig"
    Then the command fails
    And the error contains "missing.installconfig"
