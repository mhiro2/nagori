// Text the user has marked on the page with the pointer. The caret and any
// selection inside a text field are the field's own and are not reported.

/// The page's text selection when part of it lies inside `root`.
export const textSelectionIn = (root: Element | null | undefined): Selection | undefined => {
  const selection = window.getSelection();
  if (!root || !selection || selection.isCollapsed || selection.rangeCount === 0) return undefined;
  return selection.getRangeAt(0).intersectsNode(root) ? selection : undefined;
};

/// Drop the text selection when it reaches into `root`, whose text is about to
/// stand for something else.
export const clearTextSelectionIn = (root: Element | null | undefined): void => {
  textSelectionIn(root)?.removeAllRanges();
};
