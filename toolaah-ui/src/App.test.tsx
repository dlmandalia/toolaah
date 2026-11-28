import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { App } from "./routes";

describe("App skeleton", () => {
  it("renders the skeleton label", () => {
    render(<App />);
    expect(screen.getByText("toolaah-ui skeleton")).toBeTruthy();
  });
});
