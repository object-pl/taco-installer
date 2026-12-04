Feature: Agents
  The Agents workload holds Taco's own agent, one program with no Node.js, and writes its [agents.kinds.taco]
  entry into the machine.toml of the node and of the editor so that the node can start it.
  The installer edits the files with care: everything else the user wrote stays, and an entry the user wrote
  by hand is neither replaced nor removed. Kilo CLI and the Node.js runtime left the feed on 2026-12-03; an
  install that still holds them can be removed cleanly.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"

  Scenario: Uninstalling removes the entry and leaves the rest of machine.toml
    Given the feed also offers the Taco agent at version "0.7.0"
    And the settings of the editor hold "[editor]\ntab_size = 3\n"
    And I run "install --workload agents --taco-endpoint http://192.0.2.10:8000/v1 --taco-model demo-model"
    When I run "uninstall --all"
    Then the command succeeds
    And the editor settings contain "tab_size = 3"
    And the editor settings do not have the agent kind "taco"

  Scenario: A machine.toml that is not TOML is left as it is
    Given the feed also offers the Taco agent at version "0.7.0"
    And the settings of the node hold "this = is not = toml"
    When I run "install --package taco-agent --taco-endpoint http://192.0.2.10:8000/v1 --taco-model demo-model"
    Then the command fails
    And the error contains "not valid TOML"
    And the node settings contain "this = is not = toml"
    And the package "taco-agent" is not installed

  # What an installer from before 2026-12-03 left: agent-kilo, node-runtime as its dependency, the [agents.kinds.kilo]
  # entry in both machine.toml files, kilo.json. The feed lists neither package any more. Removing needs no feed.

  Scenario: An old install with Kilo and the Node.js runtime is removed with modify
    Given the settings of the node hold "# my machine\n[agents.repos]\ndemo = \"/home/me/demo\"\n"
    And the settings of the editor hold "[editor]\ntab_size = 3\n"
    And an older installer left agent-kilo at version "0.5.0" and node-runtime at version "22.0.0" installed
    When I run "modify --remove agent-kilo"
    Then the command succeeds
    And the package "agent-kilo" is not installed
    And the package "node-runtime" is not installed
    And the node settings do not have the agent kind "kilo"
    And the editor settings do not have the agent kind "kilo"
    And the node settings contain "# my machine"
    And the node settings contain "demo = \"/home/me/demo\""
    And the editor settings contain "tab_size = 3"
    And the Kilo configuration is gone

  Scenario: An old install with Kilo and the Node.js runtime is removed with uninstall
    Given the settings of the node hold "# my machine\n[agents.repos]\ndemo = \"/home/me/demo\"\n"
    And the settings of the editor hold "[editor]\ntab_size = 3\n"
    And an older installer left agent-kilo at version "0.5.0" and node-runtime at version "22.0.0" installed
    When I run "uninstall --all"
    Then the command succeeds
    And the package "agent-kilo" is not installed
    And the package "node-runtime" is not installed
    And the node settings do not have the agent kind "kilo"
    And the editor settings do not have the agent kind "kilo"
    And the node settings contain "demo = \"/home/me/demo\""
    And the editor settings contain "tab_size = 3"
    And the Kilo configuration is gone

  Scenario: A hand-written entry stays when an old install with Kilo is removed
    Given the settings of the node hold "[agents.kinds.mine]\nprogram = \"/usr/bin/mine\"\n"
    And an older installer left agent-kilo at version "0.5.0" and node-runtime at version "22.0.0" installed
    When I run "uninstall --all"
    Then the command succeeds
    And the node settings contain "/usr/bin/mine"
    And the node settings do not have the agent kind "kilo"

  # Taco's own agent: one program, no Node.js. The entry holds its provider, endpoint, model and context size as
  # options, and an optional key in the env table of the entry only.

  Scenario: The Taco agent entry is written into both files with its options
    Given the feed also offers the Taco agent at version "0.7.0"
    And the settings of the node hold "# my machine\n[agents.repos]\ndemo = \"/home/me/demo\"\n"
    When I run "install --package taco-agent --taco-endpoint http://192.0.2.10:8000/v1 --taco-model demo-model --taco-context-tokens 65536"
    Then the command succeeds
    And the package "taco-agent" is installed at version "0.7.0"
    And the package "node-runtime" is not installed
    And the node settings have the Taco agent kind with the arguments "--endpoint http://192.0.2.10:8000/v1 --model demo-model --context-tokens 65536"
    And the editor settings have the Taco agent kind with the arguments "--endpoint http://192.0.2.10:8000/v1 --model demo-model --context-tokens 65536"
    And the node settings contain "# my machine"
    And the node settings contain "demo = \"/home/me/demo\""
    And in the node settings the agent kind "taco" does not have the variable "TACO_AGENT_KEY"

  Scenario: The Taco agent has no default server and nothing is installed without one
    Given the feed also offers the Taco agent at version "0.7.0"
    When I run "install --package taco-agent"
    Then the command fails
    And the error contains "model server"
    And the package "taco-agent" is not installed

  Scenario: The address and the model of the Taco agent are checked
    Given the feed also offers the Taco agent at version "0.7.0"
    When I run "install --package taco-agent --taco-endpoint 192.0.2.10 --taco-model demo-model"
    Then the command fails
    And the error contains "must be a URL"
    When I run "install --package taco-agent --taco-endpoint http://192.0.2.10:8000/v1"
    Then the command fails
    And the error contains "model id"
    And the package "taco-agent" is not installed

  Scenario: The provider anthropic needs no address and takes its key as ANTHROPIC_API_KEY
    Given the feed also offers the Taco agent at version "0.7.0"
    And the environment variable "TACO_TEST_KEY" is set to "example-key-123"
    When I run "install --package taco-agent --taco-provider anthropic --taco-key-env TACO_TEST_KEY"
    Then the command succeeds
    And the node settings have the Taco agent kind with the arguments "--provider anthropic"
    And in the node settings the agent kind "taco" has the variable "ANTHROPIC_API_KEY"
    And in the node settings the agent kind "taco" does not have the variable "TACO_AGENT_KEY"
    And the key "example-key-123" is stored only in the machine settings
    And the output does not contain "example-key-123"

  Scenario: A key of the Taco agent is read from a variable, never from an argument, and stored in its entry only
    Given the feed also offers the Taco agent at version "0.7.0"
    And the environment variable "TACO_TEST_KEY" is set to "example-key-123"
    When I run "install --package taco-agent --taco-endpoint http://192.0.2.10:8000/v1 --taco-model demo-model --taco-key-env TACO_TEST_KEY"
    Then the command succeeds
    And in the node settings the agent kind "taco" has the variable "TACO_AGENT_KEY"
    And in the editor settings the agent kind "taco" has the variable "TACO_AGENT_KEY"
    And the key "example-key-123" is stored only in the machine settings
    When I run "install --package taco-agent --taco-key-env NOT_SET_ANYWHERE"
    Then the command fails
    And the error contains "NOT_SET_ANYWHERE"

  Scenario: Changing the endpoint of an installed Taco agent keeps the key
    Given the feed also offers the Taco agent at version "0.7.0"
    And the environment variable "TACO_TEST_KEY" is set to "example-key-123"
    And I run "install --package taco-agent --taco-endpoint http://192.0.2.10:8000/v1 --taco-model demo-model --taco-key-env TACO_TEST_KEY"
    When I run "taco-agent --taco-endpoint http://192.0.2.20:9000/v1 --taco-model other-model"
    Then the command succeeds
    And the node settings have the Taco agent kind with the arguments "--endpoint http://192.0.2.20:9000/v1 --model other-model"
    And in the node settings the agent kind "taco" has the variable "TACO_AGENT_KEY"

  Scenario: Removing the Taco agent removes its entries and keeps the rest of machine.toml
    Given the feed also offers the Taco agent at version "0.7.0"
    And the settings of the node hold "# my machine\n[agents.repos]\ndemo = \"/home/me/demo\"\n"
    And I run "install --package taco-agent --taco-endpoint http://192.0.2.10:8000/v1 --taco-model demo-model"
    When I run "modify --remove taco-agent"
    Then the command succeeds
    And the node settings do not have the agent kind "taco"
    And the node settings contain "# my machine"
    And the node settings contain "demo = \"/home/me/demo\""
    And the editor settings file does not exist

  Scenario: A Taco agent entry that the user wrote is kept
    Given the feed also offers the Taco agent at version "0.7.0"
    And the settings of the node hold "[agents.kinds.taco]\nprogram = \"/opt/taco-agent\"\nargs = [\"--model\", \"mine\"]\n"
    When I run "install --package taco-agent --taco-endpoint http://192.0.2.10:8000/v1 --taco-model demo-model"
    Then the command succeeds
    And the error contains "is not the installer"
    And the node settings contain "/opt/taco-agent"
    And the editor settings have the Taco agent kind with the arguments "--endpoint http://192.0.2.10:8000/v1 --model demo-model"

  Scenario: The Agents workload installs the Taco agent and asks for its server
    Given the feed also offers the Taco agent at version "0.7.0"
    When I run "install --workload agents"
    Then the command fails
    And the error contains "taco-agent needs"
    When I run "install --workload agents --taco-endpoint http://192.0.2.10:8000/v1 --taco-model demo-model"
    Then the command succeeds
    And the package "taco-agent" is installed at version "0.7.0"
    And the node settings have the Taco agent kind with the arguments "--endpoint http://192.0.2.10:8000/v1 --model demo-model"
