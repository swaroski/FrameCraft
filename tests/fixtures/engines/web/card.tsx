import { AbsoluteFill, interpolate, spring, useCurrentFrame, useVideoConfig, Sequence } from "remotion";
export default function Card({ title }: { title: string }) {
  const f = useCurrentFrame(), { fps } = useVideoConfig();
  const s = spring({ frame: f, fps, config: { damping: 12 } });
  return (
    <AbsoluteFill style={{ background: "#101828", color: "white", font: "700 110px sans-serif", alignItems: "center", justifyContent: "center" }}>
      <div style={{ transform: `scale(${s})` }}>{title}</div>
      <Sequence from={15} style={{ alignItems: "center", justifyContent: "flex-end" }}><div style={{ fontSize: 48, opacity: interpolate(f, [15, 30], [0, 1], { extrapolateRight: "clamp" }), marginBottom: 90 }}>frame {f}</div></Sequence>
    </AbsoluteFill>
  );
}
