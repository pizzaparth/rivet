import data from './data/files.json'

export const GLOBALS = data.files.findIndex((f) => f.name === 'globals.py')
/** Every file that imports globals.py. */
export const dependents = new Set(
  data.imports.filter(([, to]) => to === GLOBALS).map(([from]) => from),
)
