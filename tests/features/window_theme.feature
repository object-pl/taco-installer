@window
Feature: The theme of the editor
  The window uses the theme that the editor uses: `theme` in machine.toml of the settings folder. Without one it is
  Dark, the default of the editor. Every theme keeps the accessibility tree clean and the design system.

  Scenario Outline: The window takes the theme named in machine.toml
    Given a signed stable feed with the editor workload at version "1.0.0"
    And the editor workload is installed
    And the editor uses the theme "<theme>"
    And the window is open
    When I wait until I see "Taco on this computer"
    Then the window uses the colours of the theme "<theme>"
    And the accessibility audit is clean
    And the screen follows the design system

    Examples:
      | theme          |
      | light          |
      | dark           |
      | ember          |
      | tidewater      |
      | contrast-night |
      | dune           |
      | parchment      |
      | contrast-day   |

  Scenario: Dark is the theme when nothing is set
    Given a signed stable feed with the editor workload at version "1.0.0"
    And the window is open
    Then the window uses the colours of the theme "dark"
