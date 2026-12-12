/** jsdom has no layout, which CodeMirror asks for when it measures and scrolls. */
const none = () => ({ length: 0, item: () => null, [Symbol.iterator]: [][Symbol.iterator] }) as unknown as DOMRectList;
const box = () => ({ top: 0, left: 0, bottom: 0, right: 0, width: 0, height: 0, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;
Range.prototype.getClientRects = none;
Range.prototype.getBoundingClientRect = box;
