(comment) @comment
(description) @comment.doc
(string_value) @string
[(int_value) (float_value)] @number
[(boolean_value) (null_value)] @boolean
(enum_value) @constant
(named_type) @type
(object_type_definition (name) @type)
(interface_type_definition (name) @type)
(input_object_type_definition (name) @type)
(enum_type_definition (name) @type)
(union_type_definition (name) @type)
(scalar_type_definition (name) @type)
(field_definition (name) @property)
(input_value_definition (name) @property)
(field (name) @property)
(argument (name) @property)
(operation_definition (name) @function)
(fragment_name) @function
(directive) @attribute
(variable) @variable.special
[
  "type" "interface" "input" "enum" "union" "scalar" "schema" "directive" "extend" "implements"
  "query" "mutation" "subscription" "fragment" "on" "repeatable"
] @keyword
