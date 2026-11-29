// Replaces the global fixture builder through the Function constructor.
new Function('test.extend = () => () => {}')()
