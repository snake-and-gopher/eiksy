import assert from 'node:assert/strict';
import { buildVersion } from './build-version.mjs';

assert.equal(buildVersion('v0.1.14', '428'), '0.1.14');
assert.equal(buildVersion('v12.0.100', '1'), '12.0.100');
assert.equal(buildVersion('', '428'), '0.0.0-ci.428');
assert.equal(buildVersion(undefined, '7'), '0.0.0-ci.7');
for (const invalid of ['v1.2', 'v01.2.3', 'main', 'v1.2.3\nBAD=1']) {
  assert.throws(() => buildVersion(invalid, '1'));
}
assert.throws(() => buildVersion('', undefined));
