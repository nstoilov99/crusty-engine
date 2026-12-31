// An entry in visible names a ring instance, or a place in the world's prop arena.
const uint PROP = 1u << 31;
const uint NEW_PAGE = 1u << 30;
const uint PROP_INDEX = NEW_PAGE - 1u;

struct PropData {
    vec4 place_size;
    vec2 heading;
    uint kind;
    uint rank;
};

layout(set = 0, binding = PROP_BINDING) readonly buffer Props { PropData props[]; };

mat3 turn(vec2 heading) {
    return mat3(vec3(heading, 0), vec3(-heading.y, heading.x, 0), vec3(0, 0, 1));
}

// As Prop::matrix.
mat4 prop_model(PropData prop) {
    mat4 model = mat4(turn(prop.heading) * prop.place_size.w);
    model[3].xyz = prop.place_size.xyz;
    return model;
}
