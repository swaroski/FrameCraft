// The `video/react` module: frame-driven React components.
import * as React from "react";
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import * as video from "video";
const Frame = React.createContext(0);
const Offset = React.createContext({ from: 0, length: Infinity });
export const useFrame = () => React.useContext(Frame) - React.useContext(Offset).from;
export const useTime = () => useFrame() / video.fps;
export const useVideo = () => video;
/** Shows children from a frame, for a length; inside it, frames count from zero. */
export function Sequence({ from = 0, length = Infinity, durationInFrames = length, children, layout, style }) {
  const f = useFrame(), o = React.useContext(Offset);
  if (f < from || f >= from + durationInFrames) return null;
  const inner = React.createElement(Offset.Provider, { value: { from: o.from + from, length: durationInFrames } }, children);
  return layout === "none" ? inner : React.createElement("div", { style: { position: "absolute", inset: 0, display: "flex", flexDirection: "column", ...style } }, inner);
}
export const useLength = () => { const { length } = React.useContext(Offset); return Number.isFinite(length) ? length : Math.round(video.duration * video.fps); };
export function mount(Component, props = video.props) {
  const root = createRoot(video.root());
  const draw = (_, f) => flushSync(() => root.render(React.createElement(Frame.Provider, { value: f }, React.createElement(Component, props))));
  draw(0, 0);
  video.onFrame(draw);
}
