import '@testing-library/jest-dom/vitest';
import { afterEach } from 'vitest';
import { clearMocks } from '@tauri-apps/api/mocks';
import { useConfirm } from '../stores/confirm';
afterEach(() => {
  clearMocks();
  useConfirm.setState(useConfirm.getInitialState(), true);
});

// CodeMirror asks ranges for their geometry; jsdom's Range has none. Inert stand-ins keep it
// from throwing, which is all a unit test needs.
const noRects = () => ({ length: 0, item: () => null, [Symbol.iterator]: [][Symbol.iterator] }) as unknown as DOMRectList;
if (typeof Range !== 'undefined') {
  if (!Range.prototype.getClientRects) Range.prototype.getClientRects = noRects;
  if (!Range.prototype.getBoundingClientRect) Range.prototype.getBoundingClientRect = () => new DOMRect();
}
