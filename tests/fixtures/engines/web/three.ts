import * as THREE from "three";
import { width, height, onFrame, props } from "video";
export default () => {
  const r = new THREE.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true });
  r.setSize(width, height); document.getElementById("root")!.append(r.domElement);
  const s = new THREE.Scene(), c = new THREE.PerspectiveCamera(40, width / height, 0.1, 50); c.position.z = 6;
  const k = new THREE.Mesh(new THREE.TorusKnotGeometry(1, 0.32, 160, 24), new THREE.MeshStandardMaterial({ color: props.color, roughness: 0.3 }));
  const l = new THREE.DirectionalLight("#fff", 3); l.position.set(3, 4, 5); s.add(k, l, new THREE.AmbientLight("#88f", 1));
  return (t: number) => { k.rotation.set(t, t * 1.4, 0); r.render(s, c); };
};
