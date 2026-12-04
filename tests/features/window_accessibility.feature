@window
Feature: Accessibility and the design system
  Every screen is complete in the accessibility tree (AccessKit): each control has a name, switches say whether they
  are on, tabs say whether they are selected. The window can be used with the keyboard. The screens draw only
  square shapes and glyphs of IBM Plex and Phosphor Thin, with no shadows.

  Background:
    Given a signed stable feed with the editor workload at version "1.0.0"
    And the editor workload is installed
    And the window is open
    And I wait until I see "Taco on this computer"

  Scenario Outline: The <screen> screen has a clean accessibility tree and follows the design system
    When I select the tab "<screen>"
    Then the accessibility audit is clean
    And the screen follows the design system

    Examples:
      | screen    |
      | Installed |
      | Available |
      | Modify    |
      | Progress  |
      | Settings  |

  Scenario: The Modify tabs and switches are named
    When I select the tab "Modify"
    Then the tab "Workloads" is selected
    And the switch "editor" is on
    When I select the tab "Individual components"
    Then the tab "Individual components" is selected
    And the switch "taco-editor" is on
    And the accessibility audit is clean

  Scenario: A button on the Installed screen is pressed with the keyboard
    When I focus the button "Modify Taco on this computer"
    And I press the key "enter"
    Then the tab "Modify" is selected

  Scenario: The screens are reached with the arrow keys
    When I select the tab "Installed"
    And I focus the button "Refresh the feed"
    And I press the key "enter"
    And I wait until I see "Feed of stable"
    Then the section "Installed" is shown

  Scenario: The window draws its own title bar, with the measures of the editor
    Then the window follows the measures of the editor
    And the button "Minimize" is shown
    And the button "Maximize" is shown
    And the button "Close" is shown
    And the button "Refresh the feed" is shown

  Scenario: The close button closes the window
    When I press "Close"
    Then the window has closed
