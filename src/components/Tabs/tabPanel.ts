/** The DOM id of one tab button, derived from its panel so a page needs to invent only one id. */
export const tabId = (panelId: string, item: string): string => `${panelId}-tab-${item}`;

/**
 * The half of the WAI-ARIA tabs pattern that lives outside `Tabs`: the element rendering the
 * selected tab's content carries these props, so the tab and its panel point at each other
 * (`aria-controls` one way, `aria-labelledby` the other) and a screen reader announces which
 * tab the content belongs to.
 */
export const tabPanelProps = (
  panelId: string,
  selected: string | null,
): { id: string; role: 'tabpanel'; tabIndex: 0; 'aria-labelledby': string | undefined } => ({
  id: panelId,
  role: 'tabpanel',
  // WAI-ARIA asks for a tabbable panel: with nothing focusable inside it, a keyboard user would
  // otherwise skip the content the tabs are there to switch between.
  tabIndex: 0,
  'aria-labelledby': selected ? tabId(panelId, selected) : undefined,
});
