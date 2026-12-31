import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { Tabs } from './Tabs';
import { tabPanelProps } from './tabPanel';

const items = [
  { id: 'a', label: 'Tab A' },
  { id: 'b', label: 'Tab B' },
  { id: 'c', label: 'Tab C' },
];

/** `Tabs` is a controlled component; a small wrapper plays the role of the real parent
 *  (e.g. PhpPage), which owns `selected`, renders the panel and passes the selection back down
 *  after `onSelect`. */
function ControlledTabs() {
  const [selected, setSelected] = useState('a');
  return (
    <>
      <Tabs label="Test tabs" panelId="test-panel" items={items} selected={selected} onSelect={setSelected} />
      <div {...tabPanelProps('test-panel', selected)}>İçerik</div>
    </>
  );
}

test('mounting does not steal focus', () => {
  render(<ControlledTabs />);
  expect(document.activeElement).toBe(document.body);
});

test('ArrowRight moves both selection and DOM focus to the next tab, ArrowLeft back', async () => {
  render(<ControlledTabs />);
  const tabA = screen.getByRole('tab', { name: 'Tab A' });
  const tabB = screen.getByRole('tab', { name: 'Tab B' });
  tabA.focus();
  await userEvent.keyboard('{ArrowRight}');
  expect(document.activeElement).toBe(tabB);
  expect(tabB).toHaveAttribute('aria-selected', 'true');
  expect(tabA).toHaveAttribute('aria-selected', 'false');
  await userEvent.keyboard('{ArrowLeft}');
  expect(document.activeElement).toBe(tabA);
  expect(tabA).toHaveAttribute('aria-selected', 'true');
});

test('Home and End jump to the first and last tab', async () => {
  render(<ControlledTabs />);
  const tabA = screen.getByRole('tab', { name: 'Tab A' });
  const tabC = screen.getByRole('tab', { name: 'Tab C' });
  tabA.focus();
  await userEvent.keyboard('{End}');
  expect(document.activeElement).toBe(tabC);
  expect(tabC).toHaveAttribute('aria-selected', 'true');
  await userEvent.keyboard('{Home}');
  expect(document.activeElement).toBe(tabA);
  expect(tabA).toHaveAttribute('aria-selected', 'true');
});

test('each tab points at the panel it controls', () => {
  render(<ControlledTabs />);
  const panel = screen.getByRole('tabpanel');
  expect(panel.id).toBe('test-panel');
  // WAI-ARIA: a panel has to be reachable even when it holds nothing focusable.
  expect(panel).toHaveAttribute('tabindex', '0');
  for (const item of items) {
    const tab = screen.getByRole('tab', { name: item.label });
    expect(tab.id).toBeTruthy();
    expect(tab).toHaveAttribute('aria-controls', 'test-panel');
  }
  // The panel is named by whichever tab is selected right now.
  expect(panel).toHaveAttribute('aria-labelledby', screen.getByRole('tab', { name: 'Tab A' }).id);
});
