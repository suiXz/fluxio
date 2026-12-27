import { readFileSync } from 'node:fs';

// The version of the app, as in the release: 1.2 for 1.2.3.
const plist = readFileSync('../packaging/Info.plist', 'utf8');
const found = plist.match(/CFBundleShortVersionString<\/key>\s*<string>(\d+\.\d+)\.\d+</);
if (!found) throw new Error('packaging/Info.plist: no version');

export const version = found[1];
