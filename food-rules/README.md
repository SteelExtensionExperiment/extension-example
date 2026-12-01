# Food Rules

Build and install the extension from the Steel checkout.

```sh
python3 package-extension.py extension-example/food-rules
```

Steel loads `extensions/food-rules.zip` at startup. Use these commands in the
world where you want to change the setting.

```mcfunction
/gamerule food_rules:food_exhaustion false
/gamerule food_rules:food_exhaustion true
```

The rule defaults to `true`. Setting it to `false` pauses accumulated
exhaustion and prevents new exhaustion from activity, damage, hunger effects,
and natural regeneration. Players can still eat, regenerate health, and take
starvation damage if their hunger bar is already empty. Setting the rule to
`true` resumes normal exhaustion.

Other extensions can register this rule under their own namespaced key by
calling `ContentRegistry::register_food_exhaustion_rule` in `Hooks::on_content`.
One extension can register the rule per server.
