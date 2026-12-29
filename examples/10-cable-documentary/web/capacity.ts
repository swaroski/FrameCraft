// Capacity of transatlantic cables on a logarithmic axis, drawn with D3.
import * as d3 from "d3";
import { width, height, props } from "video";

type Row = { cable: string; year: number; gbps: number };
export default () => {
  const rows = props.rows as Row[], m = { l: 330, r: 330, t: 40, b: 80 };
  const svg = d3.select("#root").append("svg").attr("width", width).attr("height", height).style("font-family", "Inter, sans-serif");
  const x = d3.scaleLog([0.1, 1e6], [m.l, width - m.r]);
  const y = d3.scaleBand(rows.map(r => r.cable), [m.t, height - m.b]).padding(0.34);
  const unit = (v: number) => (v >= 1000 ? `${d3.format(",")(v / 1000)} Tbit/s` : v >= 1 ? `${d3.format(",")(v)} Gbit/s` : `${v * 1000} Mbit/s`);
  const ticks = [0.1, 1, 10, 100, 1000, 10000, 100000, 1000000];
  svg.append("g").selectAll("line").data(ticks).join("line").attr("x1", d => x(d)).attr("x2", d => x(d)).attr("y1", m.t).attr("y2", height - m.b).attr("stroke", "#2a5366").attr("stroke-width", 2);
  svg.append("g").selectAll("text").data(ticks).join("text").attr("x", d => x(d)).attr("y", height - 34).attr("text-anchor", "middle").attr("fill", "#a9c6d2").attr("font-size", 24).text(d => (d >= 1000 ? `${d3.format(",")(d / 1000)} T` : d >= 1 ? `${d} G` : "100 M"));
  const row = svg.append("g").selectAll("g").data(rows).join("g").attr("transform", d => `translate(0,${y(d.cable)})`);
  row.append("text").attr("x", m.l - 26).attr("y", y.bandwidth() / 2 - 4).attr("text-anchor", "end").attr("fill", "#f2f7f9").attr("font-size", 38).attr("font-weight", 700).text(d => d.cable);
  row.append("text").attr("x", m.l - 26).attr("y", y.bandwidth() / 2 + 34).attr("text-anchor", "end").attr("fill", "#a9c6d2").attr("font-size", 28).text(d => d.year);
  const bar = row.append("rect").attr("x", m.l).attr("height", y.bandwidth()).attr("rx", 6).attr("fill", (_, i) => (i < 2 ? "#4f93ab" : "#ffb454"));
  const val = row.append("text").attr("y", y.bandwidth() / 2 + 13).attr("fill", "#f2f7f9").attr("font-size", 38).attr("font-weight", 700);
  return (t: number) => {
    const k = (i: number) => d3.easeCubicOut(Math.max(0, Math.min(1, (t - 0.5 - i * (props.gap as number)) / 1.1)));
    bar.attr("width", (d, i) => Math.max(0, (x(d.gbps) - m.l) * k(i)));
    val.attr("x", (d, i) => m.l + (x(d.gbps) - m.l) * k(i) + 20).attr("opacity", (_, i) => (k(i) > 0.02 ? 1 : 0)).text(d => unit(d.gbps));
  };
};
