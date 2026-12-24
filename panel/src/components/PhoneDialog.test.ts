import { expect, test } from "bun:test";
import { qrPath } from "./PhoneDialog";

test("a QR code keeps an empty border and grows with the text", () => {
  const code = qrPath("http://192.168.1.20:8080");
  const squares = [...code.path.matchAll(/M(\d+) (\d+)h1v1h-1z/g)].map((m) => [
    Number(m[1]),
    Number(m[2]),
  ]);
  expect(squares.length).toBeGreaterThan(100);
  for (const at of squares.flat()) {
    expect(at).toBeGreaterThanOrEqual(3);
    expect(at).toBeLessThan(code.size - 3);
  }
  expect(qrPath("http://192.168.1.20:8080/".repeat(8)).size).toBeGreaterThan(code.size);
});
