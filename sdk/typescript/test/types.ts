// Compiles only while the builder rejects misspelled properties and wrong types.
import { layer } from '../src/index.js'
// @ts-expect-error no such property
layer('text', 'a', { txet: 'x' })
// @ts-expect-error wrong type
layer('shape', 'a', { shape: 'blob' })
