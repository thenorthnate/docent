/** A Vue component as a CodeMirror widget. */
import { type App, type Component, createApp } from "vue";
import { WidgetType } from "@codemirror/view";

/** The Vue app inside each widget's element, so it's unmounted with it. */
const mounted = new WeakMap<HTMLElement, App>();
/** The element last drawn for each thing a widget shows. */
const elements = new WeakMap<object, HTMLElement>();

/** The element showing `shows`, while one is in the page. */
export function widgetElement(shows: object): HTMLElement | undefined {
  return elements.get(shows);
}

/**
 * Shows `component`, given `props`, in an element of class `className`. It's
 * an app of its own, so it gets everything it needs through its props.
 * `shows` is what the widget is of: another with the same one is the same
 * widget, so its element is kept.
 */
export class VueWidget extends WidgetType {
  constructor(
    readonly component: Component,
    readonly props: Record<string, unknown>,
    readonly className: string,
    readonly shows: object,
  ) {
    super();
  }

  eq(other: VueWidget): boolean {
    return other.shows === this.shows && other.className === this.className;
  }

  toDOM(): HTMLElement {
    const dom = document.createElement("div");
    dom.className = this.className;
    const app = createApp(this.component, this.props);
    app.mount(dom);
    mounted.set(dom, app);
    elements.set(this.shows, dom);
    return dom;
  }

  destroy(dom: HTMLElement): void {
    mounted.get(dom)?.unmount();
    mounted.delete(dom);
    if (elements.get(this.shows) === dom) elements.delete(this.shows);
  }

  /** The component handles its own clicks and typing, so using it doesn't move the cursor. */
  ignoreEvent(): boolean {
    return true;
  }
}
