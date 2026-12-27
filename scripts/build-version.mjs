import { appendFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

export function buildVersion(tag, runNumber) {
  if (tag) {
    if (!/^v(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)$/.test(tag)) {
      throw new Error('Expected release tag vX.Y.Z');
    }
    return tag.slice(1);
  }
  if (!/^[1-9]\d*$/.test(runNumber)) throw new Error('Invalid workflow run number');
  return '0.0.0-ci.' + runNumber;
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const version = buildVersion(process.env.RELEASE_TAG, process.env.GITHUB_RUN_NUMBER);
  console.log('Eiksy ' + version);
  appendFileSync(process.env.GITHUB_ENV,
    'EIKSY_VERSION=' + version + '\nTAURI_CONFIG=' + JSON.stringify({version}) + '\n');
}
