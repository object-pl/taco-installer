Feature: taco.installconfig
  The workloads, the single packages and the channel of a machine are written to a file that sets up
  another machine the same way.

  Scenario: Export, uninstall and import give the same machine
    Given a signed stable feed with the editor workload at version "1.0.0"
    And the feed also offers "node-runtime" at version "20.0.0"
    And the feed also offers "example-tool" at version "1.0.0" depending on "node-runtime"
    And I run "install --workload editor --package example-tool"
    When I run "export taco.installconfig"
    Then the command succeeds
    And the file "taco.installconfig" lists the workload "editor"
    And the file "taco.installconfig" lists the package "example-tool"
    And the file "taco.installconfig" does not list the package "node-runtime"
    And the file "taco.installconfig" does not list the package "taco-editor"
    When I run "uninstall --all"
    And I run "install --config taco.installconfig --quiet"
    Then the command succeeds
    And the package "taco-editor" is installed at version "1.0.0"
    And the package "taco-node" is installed at version "1.0.0"
    And the package "example-tool" is installed at version "1.0.0"
    And the package "node-runtime" is installed at version "20.0.0"

  Scenario: A config file that does not exist is an error
    Given a signed stable feed with the editor workload at version "1.0.0"
    When I run "install --config missing.installconfig"
    Then the command fails
    And the error contains "missing.installconfig"
