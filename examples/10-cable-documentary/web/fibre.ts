// Pulses of light bouncing down a glass fibre, drawn with Three.js.
import * as THREE from "three";
import { width, height } from "video";

export default () => {
  const r = new THREE.WebGLRenderer({ antialias: true, preserveDrawingBuffer: true });
  r.setSize(width, height);
  document.getElementById("root")!.append(r.domElement);
  const scene = new THREE.Scene();
  scene.background = new THREE.Color("#04121b");
  scene.fog = new THREE.Fog("#04121b", 9, 34);
  const cam = new THREE.PerspectiveCamera(46, width / height, 0.1, 80);
  const path = new THREE.CatmullRomCurve3([-22, -14, -6, 2, 10, 20, 32].map((x, i) => new THREE.Vector3(x, Math.sin(i * 1.3) * 1.4, Math.cos(i * 0.9) * 2.2)));
  const glass = new THREE.Mesh(
    new THREE.TubeGeometry(path, 400, 0.85, 40),
    new THREE.MeshPhysicalMaterial({ color: "#7fd0ea", transparent: true, opacity: 0.2, roughness: 0.05, side: THREE.DoubleSide, depthWrite: false }),
  );
  const rim = new THREE.LineSegments(new THREE.WireframeGeometry(new THREE.TubeGeometry(path, 90, 0.86, 10)), new THREE.LineBasicMaterial({ color: "#2f7f9c", transparent: true, opacity: 0.22 }));
  scene.add(glass, rim, new THREE.HemisphereLight("#bfefff", "#0a2a38", 2.4));
  const frames = path.computeFrenetFrames(600);
  // A ray inside the fibre zigzags between the walls.
  const at = (u: number, phase: number) => {
    const k = Math.min(599, Math.max(0, Math.floor(u * 599))), tri = Math.abs((((u * 26 + phase) % 1) + 1) % 1 * 2 - 1) * 2 - 1;
    return path.getPointAt(Math.min(1, Math.max(0, u))).addScaledVector(frames.normals[k], tri * 0.7 * Math.cos(phase * 6)).addScaledVector(frames.binormals[k], tri * 0.7 * Math.sin(phase * 6));
  };
  const pulses = ["#ff6a55", "#5fe09a", "#ffd95a"].flatMap((c, i) => [0, 1, 2].map(j => {
    const m = new THREE.LineBasicMaterial({ color: c, transparent: true, blending: THREE.AdditiveBlending });
    const line = new THREE.Line(new THREE.BufferGeometry(), m);
    const head = new THREE.Mesh(new THREE.SphereGeometry(0.11, 16, 12), new THREE.MeshBasicMaterial({ color: "#ffffff" }));
    const glow = new THREE.PointLight(c, 14, 6);
    scene.add(line, head, glow);
    return { line, head, glow, start: j / 3 + i * 0.11, phase: i / 3 + 0.05 };
  }));
  return (t: number) => {
    const u = 0.2 + t * 0.035;
    const eye = path.getPointAt(Math.min(0.9, u));
    cam.position.set(eye.x - 1, eye.y + 2.2, eye.z + 6.4);
    cam.lookAt(path.getPointAt(Math.min(1, u + 0.09)));
    for (const p of pulses) {
      const h = (p.start + t * 0.13) % 1;
      p.line.geometry.setFromPoints(Array.from({ length: 60 }, (_, i) => at(h - i * 0.0011, p.phase)));
      p.head.position.copy(at(h, p.phase));
      p.glow.position.copy(p.head.position);
    }
    r.render(scene, cam);
  };
};
