import { test } from 'node:test';
import assert from 'node:assert/strict';
import { JSDOM } from 'jsdom';
import {
  credentialsOf,
  findLoginGroups,
  findOtpTarget,
  findStandaloneUsernameFields,
  findUsernameField,
  groupOf,
  isOtpField,
  isSubmitControl,
  splitCodeFields,
} from '../../src/lib/forms.ts';
import { setCodeValue, setFieldValue } from '../../src/lib/fill.ts';

const opts = { checkLayout: false }; // jsdom has no layout

function dom(body: string): Document {
  return new JSDOM(`<!doctype html><html><body>${body}</body></html>`).window.document;
}

const $ = (d: Document, sel: string) => d.querySelector(sel) as HTMLInputElement;

test('GitHub-style login form', () => {
  const d = dom(`
    <form action="/session" method="post">
      <input type="hidden" name="authenticity_token" value="x">
      <label for="login_field">Username or email address</label>
      <input type="text" name="login" id="login_field" autocomplete="username">
      <label for="password">Password</label>
      <input type="password" name="password" id="password" autocomplete="current-password">
      <input type="submit" name="commit" value="Sign in">
    </form>`);
  const [g, ...rest] = findLoginGroups(d, opts);
  assert.equal(rest.length, 0);
  assert.equal(g!.password, $(d, '#password'));
  assert.equal(g!.username, $(d, '#login_field'));
  assert.deepEqual(g!.newPasswords, []);
  assert.equal(g!.form, d.querySelector('form'));
});

test('Google-style form: email field, password named Passwd, extra hidden inputs', () => {
  const d = dom(`
    <form>
      <input type="email" id="identifierId" name="identifier" aria-label="Email or phone">
      <div style="display:none"><input type="text" name="hiddenUser" autocomplete="username"></div>
      <input type="password" name="Passwd" aria-label="Enter your password">
      <button type="button">Next</button>
    </form>`);
  const [g] = findLoginGroups(d, opts);
  assert.equal(g!.username, $(d, '#identifierId'), 'the display:none field is skipped');
  assert.equal(g!.password, $(d, '[name=Passwd]'));
});

test('no <form>: fields found in the page, search box ignored', () => {
  const d = dom(`
    <header><input type="search" name="q" placeholder="Search"><input type="text" name="query"></header>
    <div class="login">
      <input type="text" placeholder="Логин">
      <input type="password" placeholder="Пароль">
      <div role="button">Войти</div>
    </div>`);
  const [g] = findLoginGroups(d, opts);
  assert.equal(g!.form, null);
  assert.equal(g!.username, $(d, '.login input[type=text]'));
  assert.equal(g!.password, $(d, '.login input[type=password]'));
  assert.ok(isSubmitControl(d.querySelector('[role=button]')!, g!), 'a "Войти" div acts as submit');
});

test('username chosen by hints over a nearer unrelated text field', () => {
  const d = dom(`
    <form>
      <input type="text" name="user_email" placeholder="you@example.com">
      <input type="text" name="company">
      <input type="password" name="pw">
    </form>`);
  assert.equal(findUsernameField($(d, '[name=pw]'), opts), $(d, '[name=user_email]'));
});

test('username falls back to the last text field before the password', () => {
  const d = dom(`<form><input name="a"><input name="b"><input type="password" name="c"></form>`);
  assert.equal(findLoginGroups(d, opts)[0]!.username, $(d, '[name=b]'));
});

test('Hacker News login (acct / pw) and a second, sign-up form on the same page', () => {
  const d = dom(`
    <form action="login" method="post" id="login">
      <input type="hidden" name="goto" value="news">
      username: <input type="text" name="acct" size="20" autocorrect="off" spellcheck="false" autocapitalize="off" autofocus="true">
      password: <input type="password" name="pw" size="20">
      <input type="submit" value="login">
    </form>
    <form action="login" method="post" id="signup">
      <input type="hidden" name="creating" value="t">
      username: <input type="text" name="acct">
      password: <input type="password" name="pw" autocomplete="new-password">
      <input type="submit" value="create account">
    </form>`);
  const groups = findLoginGroups(d, opts);
  assert.equal(groups.length, 2);
  const [login, signup] = groups;
  assert.equal(login!.username, $(d, '#login [name=acct]'));
  assert.equal(login!.password, $(d, '#login [name=pw]'));
  assert.equal(signup!.password, null, 'nothing to fill into a new-password field');
  assert.deepEqual(signup!.newPasswords, [$(d, '#signup [name=pw]')]);
  $(d, '#login [name=acct]').value = 'pg-new';
  $(d, '#login [name=pw]').value = 'secret';
  assert.deepEqual(credentialsOf(login!), { username: 'pg-new', password: 'secret' });
  assert.ok(isSubmitControl(d.querySelector('#login [type=submit]')!, login!));
  assert.equal(groupOf(groups, d.querySelector('#signup [type=submit]')), signup);
});

test('sign-up form: password + confirmation is a new password', () => {
  const d = dom(`
    <form>
      <input type="email" name="email">
      <input type="password" name="password">
      <input type="password" name="password2">
    </form>`);
  const [g] = findLoginGroups(d, opts);
  assert.equal(g!.password, null);
  assert.equal(g!.newPasswords.length, 2);
  $(d, '[name=email]').value = 'a@b.c';
  $(d, '[name=password]').value = 'n1';
  $(d, '[name=password2]').value = 'n1';
  assert.deepEqual(credentialsOf(g!), { username: 'a@b.c', password: 'n1' });
});

test('change-password form: current + new + confirm; the new one is saved', () => {
  const d = dom(`
    <form>
      <input type="text" name="username" autocomplete="username" value="octo">
      <input type="password" name="old">
      <input type="password" name="new_password">
      <input type="password" name="confirm_password">
    </form>`);
  const [g] = findLoginGroups(d, opts);
  assert.equal(g!.password, $(d, '[name=old]'));
  assert.deepEqual(g!.newPasswords, [$(d, '[name=new_password]'), $(d, '[name=confirm_password]')]);
  $(d, '[name=old]').value = 'old-pass';
  $(d, '[name=new_password]').value = 'new-pass';
  $(d, '[name=confirm_password]').value = 'new-pass';
  assert.deepEqual(credentialsOf(g!), { username: 'octo', password: 'new-pass' });
});

test('change-password form without hints: three fields', () => {
  const d = dom(`<form><input type="password" id="a"><input type="password" id="b"><input type="password" id="c"></form>`);
  const [g] = findLoginGroups(d, opts);
  assert.equal(g!.password, $(d, '#a'));
  assert.deepEqual(g!.newPasswords, [$(d, '#b'), $(d, '#c')]);
});

test('hidden, disabled and type=hidden fields are ignored', () => {
  const d = dom(`
    <form><input type="text" name="u"><input type="password" name="p" hidden></form>
    <form><input type="password" name="q" disabled></form>
    <form><input type="password" name="r" style="visibility:hidden"></form>
    <div style="display:none"><form><input type="password" name="s"></form></div>`);
  assert.deepEqual(findLoginGroups(d, opts), []);
});

test('empty password: nothing to save', () => {
  const d = dom(`<form><input name="u" value="me"><input type="password" name="p"></form>`);
  assert.equal(credentialsOf(findLoginGroups(d, opts)[0]!), null);
});

test('first step of a two-step login: standalone username field', () => {
  const d = dom(`
    <form><input type="email" name="identifier" autocomplete="username"><button>Далее</button></form>
    <form><input type="text" name="newsletter" placeholder="E-mail"></form>`);
  assert.deepEqual(findStandaloneUsernameFields(d, opts), [$(d, '[name=identifier]')]);
  assert.deepEqual(findLoginGroups(d, opts), []);
});

test('OTP field detection', () => {
  const d = dom(`
    <form>
      <input type="text" name="app_otp" id="app_totp" autocomplete="one-time-code" inputmode="numeric">
    </form>
    <input type="text" id="code" name="code">
    <input type="text" id="name" name="name">
    <label>Код из SMS <input type="tel" id="sms"></label>`);
  assert.ok(isOtpField($(d, '#app_totp')));
  assert.ok(isOtpField($(d, '#code')));
  assert.ok(isOtpField($(d, '#sms')));
  assert.ok(!isOtpField($(d, '#name')));
  assert.equal(findOtpTarget(d, opts), $(d, '#app_totp'), 'first OTP field when nothing is focused');
  $(d, '#name').focus();
  assert.equal(findOtpTarget(d, opts), $(d, '#name'), 'the focused text field wins');
});

test('OTP split into six boxes', () => {
  const d = dom(`<form>${'<input type="text" maxlength="1" inputmode="numeric" autocomplete="one-time-code">'.repeat(6)}</form>`);
  const boxes = Array.from(d.querySelectorAll('input')) as HTMLInputElement[];
  const run = splitCodeFields(boxes[0]!, 6, opts)!;
  assert.equal(run.length, 6);
  setCodeValue(run, '123456');
  assert.deepEqual(boxes.map((b) => b.value), ['1', '2', '3', '4', '5', '6']);
  assert.equal(splitCodeFields(boxes[1]!, 6, opts), null);
});

test('filling fires input and change events that frameworks listen to', () => {
  const w = new JSDOM(`<form><input id="u"><input id="p" type="password"></form>`).window;
  const d = w.document;
  const events: string[] = [];
  for (const id of ['u', 'p']) {
    const input = $(d, `#${id}`);
    input.addEventListener('input', (e) => events.push(`input:${id}:${(e.target as HTMLInputElement).value}:${e.bubbles}`));
    input.addEventListener('change', (e) => events.push(`change:${id}:${e.bubbles}`));
  }
  // React-style tracker: an own `value` property that hides the native setter
  const p = $(d, '#p');
  let tracked = '';
  Object.defineProperty(p, 'value', {
    configurable: true,
    get() {
      return Object.getOwnPropertyDescriptor(w.HTMLInputElement.prototype, 'value')!.get!.call(this);
    },
    set(v) {
      tracked = v;
      Object.getOwnPropertyDescriptor(w.HTMLInputElement.prototype, 'value')!.set!.call(this, v);
    },
  });
  setFieldValue($(d, '#u'), 'octo');
  setFieldValue(p, 'gh-pass-1');
  assert.equal($(d, '#u').value, 'octo');
  assert.equal(p.value, 'gh-pass-1');
  assert.equal(tracked, '', 'the native setter is used, so a framework tracker sees a change');
  assert.deepEqual(events, ['input:u:octo:true', 'change:u:true', 'input:p:gh-pass-1:true', 'change:p:true']);
  assert.equal(d.activeElement, p);
});

test('submit controls', () => {
  const d = dom(`
    <form id="f"><input name="u"><input type="password" name="p">
      <button id="b1">Sign in</button>
      <button id="b2" type="button">Show password</button>
      <button id="b3" type="reset">Clear</button>
      <input id="b4" type="image" src="x.png">
    </form>
    <button id="out" type="button">Log in</button>`);
  const g = findLoginGroups(d, opts)[0]!;
  assert.ok(isSubmitControl(d.getElementById('b1')!, g), 'button without type submits');
  assert.ok(!isSubmitControl(d.getElementById('b2')!, g), 'a non-submit button that is not "log in"');
  assert.ok(!isSubmitControl(d.getElementById('b3')!, g));
  assert.ok(isSubmitControl(d.getElementById('b4')!, g));
  assert.ok(!isSubmitControl(d.getElementById('out')!, null), 'outside any login group');
});
