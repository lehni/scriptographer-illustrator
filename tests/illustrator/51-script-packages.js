// A script runs from its file, or from a package: a `.js` folder that runs its `main.js`, with
// what it imports, and its directory, inside it.
//@file
scripts/Plain.js
//@expect
plain Plain.js scripts
//@file
scripts/Package.js
//@expect
packaged main.js Package.js
