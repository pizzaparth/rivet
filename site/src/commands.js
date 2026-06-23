/** Output Rivet gave for the Flask repository, with paths shortened. */
export const COMMANDS = [
  {
    name: 'path',
    about: 'How one function reaches another',
    command: 'rivet path Flask.wsgi_app Flask.make_response',
    output: `Flask.wsgi_app                      app.py:1627
  Flask.full_dispatch_request       app.py:1023
    Flask.finalize_request          app.py:1056
      Flask.make_response           app.py:1267`,
  },
  {
    name: 'callers',
    about: 'Every place that uses a function',
    command: 'rivet callers get_debug_flag',
    output: `get_debug_flag is called by 5
  Flask.run                         app.py:723
  ScriptInfo.load_app               cli.py:369
  run_command                       cli.py:972
  App.make_config                   sansio/app.py:493
  TestHelpers.test_get_debug_flag   test_helpers.py:340`,
  },
  {
    name: 'hotspots',
    about: 'Complicated files that keep changing',
    command: 'rivet hotspots',
    output: `score  complexity  commits  module
54252         274      198  tests/test_basic.py
40936          86      476  sansio/app.py
28028         154      182  cli.py
14276         166       86  tests/test_blueprints.py
13920          48      290  helpers.py`,
  },
  {
    name: 'search',
    about: 'Find code by describing it',
    command: 'rivet search "build a url for a view"',
    output: `59%  App.handle_url_build_error    sansio/app.py:982
     Called by :meth:\`.url_for\` if a
37%  View.as_view.view             views.py:115
35%  View.as_view.view             views.py:106`,
  },
  {
    name: 'cycles',
    about: 'Files that import each other in a loop',
    command: 'rivet cycles',
    output: `Import cycles: 2
  20 in one group, for example
    __init__.py -> app.py -> cli.py -> __init__.py
  js_example/__init__.py -> views.py -> __init__.py

Recursion: 2
  _split_blueprint_path -> _split_blueprint_path
  TaggedJSONSerializer._untag_scan -> itself`,
  },
  {
    name: 'similar',
    about: 'Code that was copied, or nearly',
    command: 'rivet similar blueprints.py:send_static_file',
    output: `100%  Flask.send_static_file            app.py:390
 59%  Flask.get_send_file_max_age       app.py:363
 59%  Blueprint.get_send_file_max_age   blueprints.py:55`,
  },
  {
    name: 'owners',
    about: 'Who knows each file best',
    command: 'rivet owners src/flask/sansio',
    output: `main author       share  authors  module
Armin Ronacher      30%      135  sansio/app.py
David Lord          34%       40  sansio/blueprints.py
David Lord          52%       18  sansio/scaffold.py`,
  },
]
