import { renderHook } from '@testing-library/react';
import { hasUnsavedChanges, useDirtyGuard, useDirtyStore } from './dirty';

beforeEach(() => useDirtyStore.setState({ flags: {} }));

test('flags aggregate and clear', () => {
  expect(hasUnsavedChanges()).toBe(false);
  useDirtyStore.getState().set('a', true);
  useDirtyStore.getState().set('b', false);
  expect(hasUnsavedChanges()).toBe(true);
  useDirtyStore.getState().set('a', false);
  expect(hasUnsavedChanges()).toBe(false);
  useDirtyStore.getState().set('a', true);
  useDirtyStore.getState().clear('a');
  expect(useDirtyStore.getState().flags).toEqual({ b: false });
});

test('useDirtyGuard mirrors the flag and clears it on unmount', () => {
  const { rerender, unmount } = renderHook(({ dirty }) => useDirtyGuard('form', dirty), { initialProps: { dirty: false } });
  expect(hasUnsavedChanges()).toBe(false);
  rerender({ dirty: true });
  expect(hasUnsavedChanges()).toBe(true);
  unmount();
  expect(hasUnsavedChanges()).toBe(false);
});
