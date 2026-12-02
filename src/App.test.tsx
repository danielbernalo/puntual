import { render, screen } from "@testing-library/react";
import App from "./App";

describe("App shell", () => {
  it("renders the product name and the sign action", () => {
    render(<App />);
    expect(screen.getByRole("heading", { name: "Puntual" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Fichar ahora" })).toBeInTheDocument();
  });
});
