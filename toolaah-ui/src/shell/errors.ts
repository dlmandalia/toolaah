import { destination, type DestinationId } from "./destinations";

/** Errors the shell can show in #content. None of them writes anything. */
export type ShellError =
  | { kind: "not_found"; route: string }
  | { kind: "screen_failed"; destination: DestinationId };

export function shellErrorMessage(error: ShellError): string {
  switch (error.kind) {
    case "not_found":
      return `No page called "${error.route}". Choose a page from the navigation.`;
    case "screen_failed":
      return `The ${destination(error.destination).label} page could not be shown. Choose a page from the navigation to continue.`;
  }
}
