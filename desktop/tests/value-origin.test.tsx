import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { ValueOrigin } from "../src/components/ValueOrigin";

const preset = { id: "p1", name: "Evening", fields: ["advanced/top_p", "ctx_size"] };

it("names the preset only for a field retained from that preset", () => {
  expect(renderToStaticMarkup(<ValueOrigin field="advanced/top_p" configured preset={preset} />))
    .toContain("Override source: preset “Evening”");
  expect(renderToStaticMarkup(<ValueOrigin field="advanced/top_k" configured preset={preset} />))
    .toContain("Override source: this launch");
  expect(renderToStaticMarkup(<ValueOrigin field="ctx_size" configured preset={null} />))
    .toContain("Override source: this launch");
});

it("suppresses stale preset provenance while the latest configuration is pending", () => {
  const html = renderToStaticMarkup(<ValueOrigin field="advanced/top_p" configured preset={preset} pending />);
  expect(html).toContain("Override source: not yet checked");
  expect(html).not.toContain("Evening");
});

it("omits provenance for an unset override even when a prior preset named it", () => {
  expect(renderToStaticMarkup(<ValueOrigin field="ctx_size" configured={false} preset={preset} />)).toBe("");
});

it("renders hostile preset names as ordinary escaped text", () => {
  const html = renderToStaticMarkup(<ValueOrigin field="ctx_size" configured
    preset={{ ...preset, name: '<img src=x onerror="alert(1)">' }} />);
  expect(html).toContain("&lt;img");
  expect(html).toContain("&quot;alert(1)&quot;");
  expect(html).not.toContain("<img");
});

it("does not claim launch provenance when a selected preset could not be verified", () => {
  expect(renderToStaticMarkup(<ValueOrigin field="ctx_size" configured presetSelected />))
    .toContain("Override source: unverified preset");
  expect(renderToStaticMarkup(<ValueOrigin field="advanced/top_k" configured presetSelected preset={preset} />))
    .toContain("Override source: this launch");
  expect(renderToStaticMarkup(<ValueOrigin field="ctx_size" configured presetSelected pending />))
    .toContain("Override source: not yet checked");
});
