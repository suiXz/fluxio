(comment) @comment
(string) @string
[(int_lit) (float_lit)] @number
[(true) (false)] @boolean
[(type) (key_type) (message_name) (enum_name) (service_name)] @type
(rpc_name) @function
[
  "syntax" "edition" "package" "option" "import" "service" "rpc" "returns" "message" "enum"
  "oneof" "repeated" "reserved" "to"
] @keyword
