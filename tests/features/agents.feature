Feature: Agents
  The Agents workload installs the Node.js runtime and the agents that need it, and writes the
  [agents.kinds.*] entries of machine.toml (the node's and the editor's) so that the node can start them.
  The installer edits the files with care: everything else the user wrote stays, and an entry the user wrote
  by hand is neither replaced nor removed.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"
    And the feed also offers the agents at version "0.5.0"

  Scenario: The Agents workload writes the agent kinds and keeps what the user wrote
    Given the settings of the node hold "# my machine\nlabels = [\"build\"]\n\n[agents.repos]\ndemo = \"/home/me/demo\" # a repository\n"
    When I run "install --workload agents --kilo-url http://192.0.2.10:8000/v1 --kilo-model demo-model"
    Then the command succeeds
    And the package "node-runtime" is installed at version "22.0.0"
    And the package "agent-claude-code" is installed at version "0.5.0"
    And the package "agent-kilo" is installed at version "0.5.0"
    And the node settings have the agent kind "claude"
    And the node settings have the agent kind "kilo"
    And the editor settings have the agent kind "claude"
    And the editor settings have the agent kind "kilo"
    And the node settings contain "# my machine"
    And the node settings contain "# a repository"
    And the node settings contain "demo = \"/home/me/demo\""
    And the node settings contain "labels = [\"build\"]"
    And the Kilo configuration names the server "http://192.0.2.10:8000/v1" and the model "demo-model"
    And in the node settings the agent kind "kilo" does not have the variable "TACO_KILO_API_KEY"

  Scenario: Removing one agent removes only its entries
    Given the settings of the node hold "# my machine\n[agents.repos]\ndemo = \"/home/me/demo\"\n"
    And I run "install --workload agents --kilo-url http://192.0.2.10:8000/v1 --kilo-model demo-model"
    When I run "modify --remove agent-kilo"
    Then the command succeeds
    And the node settings do not have the agent kind "kilo"
    And the node settings have the agent kind "claude"
    And the editor settings have the agent kind "claude"
    And the node settings contain "# my machine"
    And the node settings contain "demo = \"/home/me/demo\""
    And the Kilo configuration is gone
    When I run "modify --remove agent-claude-code"
    Then the command succeeds
    And the node settings do not have the agent kind "claude"
    And the node settings contain "demo = \"/home/me/demo\""
    And the editor settings file does not exist

  Scenario: Uninstalling removes the entries and leaves the rest of machine.toml
    Given the settings of the editor hold "[editor]\ntab_size = 3\n"
    And I run "install --workload agents --kilo-url http://192.0.2.10:8000/v1 --kilo-model demo-model"
    When I run "uninstall --all"
    Then the command succeeds
    And the editor settings contain "tab_size = 3"
    And the editor settings do not have the agent kind "claude"
    And the editor settings do not have the agent kind "kilo"

  Scenario: Kilo has no default server and nothing is installed without one
    When I run "install --package agent-kilo"
    Then the command fails
    And the error contains "OpenAI-compatible"
    And the package "agent-kilo" is not installed
    And the package "node-runtime" is not installed

  Scenario: The server address is checked
    When I run "install --package agent-kilo --kilo-url 192.0.2.10 --kilo-model demo-model"
    Then the command fails
    And the error contains "must be a URL"
    And the package "agent-kilo" is not installed

  Scenario: An API key is stored in the entry of the agent and nowhere else
    Given the environment variable "TACO_TEST_KEY" is set to "example-key-123"
    When I run "install --package agent-kilo --kilo-url http://192.0.2.10:8000/v1 --kilo-model demo-model --kilo-key-env TACO_TEST_KEY"
    Then the command succeeds
    And in the node settings the agent kind "kilo" has the variable "TACO_KILO_API_KEY"
    And the key "example-key-123" is stored only in the machine settings
    And the output does not contain "example-key-123"

  Scenario: Changing the server of an installed Kilo keeps the key
    Given the environment variable "TACO_TEST_KEY" is set to "example-key-123"
    And I run "install --package agent-kilo --kilo-url http://192.0.2.10:8000/v1 --kilo-model demo-model --kilo-key-env TACO_TEST_KEY"
    When I run "kilo --kilo-url http://192.0.2.20:9000/v1 --kilo-model other-model"
    Then the command succeeds
    And the Kilo configuration names the server "http://192.0.2.20:9000/v1" and the model "other-model"
    And in the node settings the agent kind "kilo" has the variable "TACO_KILO_API_KEY"

  Scenario: An entry that the user wrote is kept
    Given the settings of the node hold "[agents.kinds.claude]\nprogram = \"/usr/bin/node\"\nargs = [\"/opt/acp.js\"]\n"
    When I run "install --package agent-claude-code"
    Then the command succeeds
    And the error contains "is not the installer"
    And the node settings contain "/opt/acp.js"
    And the editor settings have the agent kind "claude"
    When I run "modify --remove agent-claude-code"
    Then the command succeeds
    And the node settings contain "/opt/acp.js"
    And the editor settings do not have the agent kind "claude"

  Scenario: A machine.toml that is not TOML is left as it is
    Given the settings of the node hold "this = is not = toml"
    When I run "install --package agent-claude-code"
    Then the command fails
    And the error contains "not valid TOML"
    And the node settings contain "this = is not = toml"
    And the package "agent-claude-code" is not installed

  Scenario: Updating the runtime points the agents at the new one
    Given I run "install --package agent-claude-code"
    And the feed offers the node runtime at version "23.0.0"
    When I run "update --all"
    Then the command succeeds
    And the package "node-runtime" is installed at version "23.0.0"
    And in the node settings the agent kind "claude" runs the node of node-runtime "23.0.0"
    And in the editor settings the agent kind "claude" runs the node of node-runtime "23.0.0"

  Scenario: The runtime is not removed while an agent needs it
    Given I run "install --package agent-claude-code"
    When I run "modify --remove node-runtime"
    Then the command fails
    And the error contains "needed by"
