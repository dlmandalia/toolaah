import { Component, useState, type ComponentType, type ReactNode } from "react";
import { Button, DialogProvider, Notice, Panel, ToastProvider, useDialog, useToast, type DialogControls } from "../components";
import { DESTINATIONS, destination, isDestinationId, subtitleFor, type DestinationId } from "./destinations";
import { formatDateLine } from "./dateLine";
import { shellErrorMessage, type ShellError } from "./errors";
import "./prototype.css";

/** What the Shell passes a mounted screen: `go` switches destination (the prototype's go(p)), `now` is its clock. */
export type ScreenProps = { go: (id: DestinationId) => void; now: () => Date };

/** Screen components by destination; missing ones show the "Not built yet" placeholder. */
export type ScreenMap = Partial<Record<DestinationId, ComponentType<ScreenProps>>>;

/** What the header "+ New booking" handler gets: the dialog host, the toast and the Shell clock. */
export type NewBookingUi = { dialog: DialogControls; toast: (text: string) => void; now: () => Date };

export type ShellProps = {
  screens?: ScreenMap;
  /** Destination id to open on; an unknown one shows the not_found state. */
  route?: string;
  onNewBooking?: (ui: NewBookingUi) => void;
  /** Clock for the header date line. */
  now?: () => Date;
};

type View = { active: DestinationId; error?: ShellError };

function initialView(route: string | undefined): View {
  if (route === undefined) return { active: "overview" };
  if (isDestinationId(route)) return { active: route };
  return { active: "overview", error: { kind: "not_found", route } };
}

class ScreenBoundary extends Component<{ id: DestinationId; children: ReactNode }, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  render() {
    if (this.state.failed) {
      return <Notice>{shellErrorMessage({ kind: "screen_failed", destination: this.props.id })}</Notice>;
    }
    return this.props.children;
  }
}

/** The header "+ New booking" button, inside the dialog and toast hosts. */
function NewBookingButton({ onNewBooking, now }: { onNewBooking?: (ui: NewBookingUi) => void; now: () => Date }) {
  const dialog = useDialog();
  const toast = useToast();
  return (
    <Button variant="primary" onClick={() => onNewBooking?.({ dialog, toast, now })}>
      + New booking
    </Button>
  );
}

/** The prototype's app frame after sign-in, with no sign-in: nav, header, notice, content, footer. */
export function Shell({ screens = {}, route, onNewBooking, now = () => new Date() }: ShellProps) {
  const [view, setView] = useState<View>(() => initialView(route));
  const page = destination(view.active);
  const Screen = screens[view.active];
  const go = (id: DestinationId) => setView({ active: id });

  let content: ReactNode;
  if (view.error) {
    content = <Notice>{shellErrorMessage(view.error)}</Notice>;
  } else if (Screen) {
    content = (
      <ScreenBoundary key={view.active} id={view.active}>
        <Screen go={go} now={now} />
      </ScreenBoundary>
    );
  } else {
    content = (
      <Panel>
        <h2>{page.label}</h2>
        <p>Not built yet</p>
      </Panel>
    );
  }

  return (
    <DialogProvider>
      <ToastProvider>
        <div id="app">
          <aside>
            <strong>Bullion Trading Dashboard</strong>
            <p>Single-operator workspace · API-first</p>
            <nav id="nav" aria-label="Main navigation">
              {DESTINATIONS.map((d) => {
                const active = d.id === view.active;
                return (
                  <button
                    key={d.id}
                    className={active ? "active" : undefined}
                    aria-current={active ? "page" : undefined}
                    onClick={() => go(d.id)}
                  >
                    {d.label}
                  </button>
                );
              })}
            </nav>
            <p>DEMO · No live transactions</p>
          </aside>
          <main>
            <header>
              <div>
                <div className="eyebrow">{formatDateLine(now())}</div>
                <h1 id="title">{page.title}</h1>
                <div className="muted" id="subtitle">
                  {subtitleFor(view.active)}
                </div>
              </div>
              <NewBookingButton onNewBooking={onNewBooking} now={now} />
            </header>
            <div className="notice">
              Interactive design demo. Figures and parties are illustrative; refresh resets all changes.
            </div>
            <section id="content">{content}</section>
            <footer>Phase one · Money balances entered manually · Tally connection planned later</footer>
          </main>
        </div>
      </ToastProvider>
    </DialogProvider>
  );
}
