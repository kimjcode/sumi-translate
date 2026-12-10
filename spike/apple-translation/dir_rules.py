import re, sys
cjk = re.compile(r'[㐀-䶿一-鿿]')
STOP = set("the a an is are was were be been to of in on at for with from by as and or but not no it its this that these those i you he she we they my your our their me us them when if then than so do does did has have had will would can could should may might please there here what which who how why all some any like just also still about into out up".split())
def toks(s): return re.findall(r"[A-Za-z][A-Za-z0-9_'’./:-]*", s)
def is_ident(t): return bool(re.search(r"[_/.:0-9]", t) or re.search(r"[a-z][A-Z]", t) or (t.isupper() and len(t) > 4))
def ratio_rule(s):
    nonws = [c for c in s if not c.isspace()]
    return 'zh' if len(cjk.findall(s)) * 5 > len(nonws) else 'en'
def word_rule(s):
    return 'zh' if len(cjk.findall(s)) > len(re.findall(r'[A-Za-z]+(?:[\'’-][A-Za-z]+)*', s)) else 'en'
def skeleton_rule(s):
    han = len(cjk.findall(s))
    if han == 0: return 'en'
    ts = toks(s)
    if not any(t.lower().strip(".,:'’") in STOP for t in ts): return 'zh'
    words = sum(1 for t in ts if not is_ident(t))
    return 'zh' if han > words else 'en'
rules = [('ratio', ratio_rule), ('word', word_rule), ('skeleton', skeleton_rule)]
def run(cases, show):
    err = {n: [] for n, _ in rules}
    for k, (s, exp) in enumerate(cases, 1):
        for n, f in rules:
            if f(s) != exp: err[n].append(k)
    for n, _ in rules: print(f"  {n:9s} 錯 {len(err[n])}/{len(cases)} {err[n] if show else ''}")
raw = open(sys.argv[1], encoding='utf-8').read()
segs = [s.strip() for s in re.split(r'^---$', raw, flags=re.M) if s.strip()]
exp = ['en']*20
for i in (4,14,15,16,17,18): exp[i-1] = 'zh'
print("20 段正式樣本："); run(list(zip(segs, exp)), True)
adv = [("這個 NullPointerException 很煩",'zh'),("請幫我 review 這個 PR",'zh'),("staging 的 healthcheck 又 timeout 了",'zh'),
("改用 useEffect 之後 re-render 次數變少",'zh'),("把 ENABLE_EXPERIMENTAL_FEATURE_FLAG 關掉",'zh'),("Jira 上的 ticket 請 assign 給我",'zh'),
("這個 PR 修了 race condition",'zh'),("OK",'en'),("好",'zh'),("Please update the 設定 page",'en'),
("The error says 連線逾時 when I open it",'en'),("Use 繁體中文 for all strings",'en'),
("kubectl rollout restart deployment/api-server 之後就好了",'zh'),("https://example.com/very/long/path/to/resource 打不開",'zh'),
("v2.3.1 版本",'zh'),("I think 這樣比較好",'zh'),("Merge 之前記得跑 lint and test",'zh'),("Thanks! 收到",'zh'),
("Can you check 這個 build log?",'en'),("deprecated API 不要再用了",'zh')]
print("20 個自擬邊界測例："); run(adv, True)
for k,(s,e) in enumerate(adv,1): print(f"  {k:2d} {e} {s}")
